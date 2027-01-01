use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, bail};
use rustix::{
    io::Errno,
    process::{Resource, Rlimit},
};
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{OwnedSemaphorePermit, Semaphore},
};

use super::{gates::Exiting, log};
use crate::protocol::{self, Body, Method, Request, Response, timing};
use running::{AtShare, Running};

mod running;

/// A request past these is refused at once, so a few that hang cannot keep the
/// daemon from accepting the rest.
const MAX_REQUESTS: usize = 128;
const RESERVED_DESCRIPTORS: usize = 512;
const MIN_LONG_LIVED: usize = 64;

pub(super) async fn refuse_while_exiting(mut stream: UnixStream, exiting: Option<Exiting>) {
    // An exit that waited holds back new work until the daemon has exited.
    let exiting = exiting.unwrap_or(Exiting {
        exit: crate::protocol::Exit::Restart,
    });
    let read = protocol::read::<Request>(&mut stream);
    let Ok(Ok(request)) = tokio::time::timeout(timing::REQUEST_READ_TIMEOUT, read).await else {
        return;
    };
    let body = Body::error(exiting.code(), &exiting);
    let response = Response::new(request.id, body);
    let _ = protocol::write(&mut stream, &response).await;
}

/// Separate limits, so connections that stay open, such as executions and
/// waits, cannot take the capacity of the requests that end them.
pub(super) struct Capacity {
    requests: Limit,
    running: Arc<Running>,
    long_lived: Limit,
}

struct Limit {
    permits: Arc<Semaphore>,
    limit: usize,
    full: AtomicBool,
}

pub(super) struct Slot {
    _permit: Option<OwnedSemaphorePermit>,
    _running: Option<running::Entry>,
}

impl Capacity {
    pub(super) fn for_descriptors(limit: u64) -> Self {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let long_lived = limit
            .saturating_sub(MAX_REQUESTS + RESERVED_DESCRIPTORS)
            .clamp(MIN_LONG_LIVED, Semaphore::MAX_PERMITS);
        Self::new(MAX_REQUESTS, long_lived)
    }

    /// One method holds at most half the request slots, so many clients sending
    /// the same request at once leave room for every other.
    pub(super) fn new(requests: usize, long_lived: usize) -> Self {
        Self {
            requests: Limit::new(requests),
            running: Arc::new(Running::new(requests.div_ceil(2))),
            long_lived: Limit::new(long_lived),
        }
    }

    pub(super) fn admit(&self, method: &Method) -> Result<Slot> {
        if method.holds_connection() {
            return self.long_lived();
        }
        if method.controls_daemon() {
            return Ok(Slot {
                _permit: None,
                _running: None,
            });
        }
        self.request(method.name())
    }

    pub(super) fn long_lived(&self) -> Result<Slot> {
        let Some(permit) = self.long_lived.try_acquire() else {
            self.long_lived
                .log_full("refusing long-lived connections", "");
            bail!(
                "the daemon already serves its limit of {} long-lived connections",
                self.long_lived.limit
            );
        };
        Ok(Slot {
            _permit: Some(permit),
            _running: None,
        })
    }

    pub(super) fn request(&self, name: String) -> Result<Slot> {
        let Some(permit) = self.requests.try_acquire() else {
            let held = self.running.summary();
            self.requests
                .log_full("refusing requests", &format!("; running: {held}"));
            bail!(
                "the daemon is busy: all {} request slots are held by {held}; retry once they finish, or run `shoal daemon restart` if they hang",
                self.requests.limit
            );
        };
        let running = match self.running.start(name.clone()) {
            Ok(running) => running,
            Err(AtShare { first }) => {
                let (share, limit) = (self.running.share(), self.requests.limit);
                let held = self.running.summary();
                if first {
                    log!(
                        "refusing {name} at its share of {share} of the {limit} request slots; running: {held}"
                    );
                }
                bail!(
                    "the daemon is busy: {name} holds its share of {share} of the {limit} request slots, with {held} running; retry once they finish, or run `shoal daemon restart` if they hang"
                );
            }
        };
        Ok(Slot {
            _permit: Some(permit),
            _running: Some(running),
        })
    }
}

impl Limit {
    fn new(limit: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(limit)),
            limit,
            full: AtomicBool::new(false),
        }
    }

    fn try_acquire(&self) -> Option<OwnedSemaphorePermit> {
        let permit = self.permits.clone().try_acquire_owned().ok()?;
        self.full.store(false, Ordering::Relaxed);
        Some(permit)
    }

    fn log_full(&self, refusing: &str, details: &str) {
        if !self.full.swap(true, Ordering::Relaxed) {
            log!("{refusing} at the limit of {}{details}", self.limit);
        }
    }
}

/// Room for thousands of connections, within the per-process limit macOS
/// accepts (`OPEN_MAX`).
const DESCRIPTOR_TARGET: u64 = 10_240;

/// launchd starts services with a soft limit of 256.
pub(super) fn raise_descriptor_limit() -> u64 {
    let limit = rustix::process::getrlimit(Resource::Nofile);
    // No limit is infinity, which no target exceeds.
    let current = limit.current.unwrap_or(u64::MAX);
    let target = limit
        .maximum
        .map_or(DESCRIPTOR_TARGET, |maximum| maximum.min(DESCRIPTOR_TARGET));
    if current >= target {
        return current;
    }
    let raised = Rlimit {
        current: Some(target),
        maximum: limit.maximum,
    };
    match rustix::process::setrlimit(Resource::Nofile, raised) {
        Ok(()) => target,
        Err(error) => {
            log!("raise open file limit from {current} to {target}: {error}");
            current
        }
    }
}

const ACCEPT_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Running out of descriptors or a client that hung up before acceptance
/// passes, so those failures wait and retry instead of stopping the daemon.
pub(super) async fn accept(listener: &UnixListener) -> io::Result<UnixStream> {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => return Ok(stream),
            Err(error) if transient(&error) => {
                log!("accept connection: {error}; retrying");
                tokio::time::sleep(ACCEPT_RETRY_DELAY).await;
            }
            Err(error) => return Err(error),
        }
    }
}

fn transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionAborted | io::ErrorKind::Interrupted
    ) || matches!(
        Errno::from_io_error(error),
        Some(Errno::MFILE | Errno::NFILE | Errno::NOBUFS | Errno::NOMEM)
    )
}

#[cfg(test)]
mod tests;
