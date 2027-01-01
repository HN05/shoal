//! Refuse a request of another protocol, even one whose method this release
//! cannot read. A newer Shoal's request shows that an update reached the
//! machine: it waits while this daemon restarts onto the update, and the
//! user hears once when no restart will.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::Result;
use tokio::net::UnixStream;

use super::{
    Manager,
    auto_update::{Executable, FORCE, Restart},
    log,
    notifications::AlertKind,
};
use crate::protocol::{self, Body, Encoding, Envelope, ErrorCode, Request, Response, Work};

/// What this daemon knows of its own restarts, which decides how it refuses
/// a request of another protocol.
pub(super) struct Mismatches {
    /// The executable whose replacement restarts this daemon, when it
    /// recorded one.
    executable: Option<Arc<Executable>>,
    /// Running under the OS service manager.
    managed: bool,
    /// The user heard that no restart brings this daemon to a newer Shoal.
    told: AtomicBool,
}

impl Mismatches {
    pub(super) fn new(executable: Option<Arc<Executable>>, managed: bool) -> Self {
        Self {
            executable,
            managed,
            told: AtomicBool::new(false),
        }
    }

    /// Whether this daemon speaks the request's `protocol`; when not, it
    /// refused the request `request_id` on `stream`.
    pub(super) async fn speaks(
        &self,
        manager: &Manager,
        stream: &mut UnixStream,
        request_id: u64,
        protocol: u32,
    ) -> Result<bool> {
        if protocol == protocol::VERSION {
            return Ok(true);
        }
        let encoding = Encoding::MessagePack;
        (self.refuse(manager, stream, encoding, request_id, protocol)).await?;
        Ok(false)
    }

    /// Refuse the request `request_id` of `protocol`, which is not this
    /// daemon's, on `stream`, in the `encoding` its connection chose.
    pub(super) async fn refuse(
        &self,
        manager: &Manager,
        stream: &mut UnixStream,
        encoding: Encoding,
        request_id: u64,
        protocol: u32,
    ) -> Result<()> {
        let restart = (self.executable.as_ref())
            .map_or(Restart::Unneeded, |executable| executable.restart(manager));
        let refusal = refusal(protocol, self.managed, restart);
        let body = refusal.body(protocol);
        encoding
            .write(stream, &Response::new(request_id, body))
            .await?;
        if let Some(message) = self.alert(&refusal, protocol) {
            tell_user(manager, message).await;
        }
        Ok(())
    }

    /// What to tell the user of `refusal` of a request of `protocol`: only
    /// that no restart brings this daemon to a newer Shoal, and only once.
    fn alert(&self, refusal: &Refusal, protocol: u32) -> Option<String> {
        let Refusal::Stranded(stranded) = refusal else {
            return None;
        };
        let told = self.told.swap(true, Ordering::Relaxed);
        (!told).then(|| stranded.message(protocol))
    }
}

/// A request's frame as this daemon reads it.
#[derive(Debug)]
pub(super) enum Frame {
    Request(Box<Request>),
    /// A request of another protocol whose method this daemon's release
    /// does not decode, which it refuses as of that protocol.
    OtherProtocol {
        id: u64,
        protocol: u32,
    },
}

/// Read a request from `payload`, a frame in `encoding`. Requests that
/// every release reads, such as an exit, decode whatever their protocol, so
/// only one this release cannot read falls back to the envelope every
/// release's request carries.
pub(super) fn read(encoding: Encoding, payload: &[u8]) -> Result<Frame> {
    let error = match encoding.decode::<Request>(payload) {
        Ok(request) => return Ok(Frame::Request(Box::new(request))),
        Err(error) => error,
    };
    match encoding.decode::<Envelope>(payload) {
        Ok(envelope) if envelope.protocol != protocol::VERSION => Ok(Frame::OtherProtocol {
            id: envelope.id,
            protocol: envelope.protocol,
        }),
        _ => Err(error),
    }
}

/// How this daemon refuses a request of another protocol.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// An older Shoal's, which runs on as its release left it.
    Older,
    /// A newer Shoal's, which runs once this daemon restarts onto the update
    /// that replaced its executable, which this work holds back.
    Restarting(Vec<Work>),
    /// A newer Shoal's, which runs once the hub's rollout switches this
    /// daemon onto the update.
    HeldByRollout,
    /// A newer Shoal's, which no restart of this daemon's own answers.
    Stranded(Stranded),
}

/// Why no restart of its own brings this daemon to a newer Shoal.
#[derive(Debug, PartialEq, Eq)]
enum Stranded {
    /// Its service starts an executable that no update replaced, as when the
    /// update installed Shoal at another path.
    Service,
    /// It runs in the foreground, which restarts only when told to.
    Foreground,
}

/// How a daemon `managed` by a service manager, which `restart`s onto its
/// executable, refuses a request of `protocol`, which is not its own.
fn refusal(protocol: u32, managed: bool, restart: Restart) -> Refusal {
    if protocol < protocol::VERSION {
        return Refusal::Older;
    }
    match restart {
        Restart::OnceWorkAllows(blocking) => Refusal::Restarting(blocking),
        Restart::AtRolloutSwitch => Refusal::HeldByRollout,
        Restart::Unneeded if managed => Refusal::Stranded(Stranded::Service),
        Restart::Unneeded => Refusal::Stranded(Stranded::Foreground),
    }
}

impl Refusal {
    /// The answer to a request of `protocol`.
    fn body(&self, protocol: u32) -> Body {
        let speaks = format!(
            "the daemon speaks protocol {}, the request {protocol}",
            protocol::VERSION
        );
        match self {
            Self::Older => Body::error(
                ErrorCode::ProtocolMismatch,
                format!(
                    "{speaks}; the request comes from an older Shoal than the daemon, so run it again with the installed version"
                ),
            ),
            Self::Restarting(blocking) => Body::error(
                ErrorCode::Updating,
                format!("{speaks}; {}", restarting(blocking)),
            ),
            Self::HeldByRollout => Body::error(
                ErrorCode::UpdateHeldByRollout,
                format!(
                    "{speaks}; it restarts onto the installed update once the hub's rollout switches this machine"
                ),
            ),
            Self::Stranded(stranded) => {
                Body::error(ErrorCode::ProtocolMismatch, stranded.message(protocol))
            }
        }
    }
}

/// What ends the wait for a restart onto the update that `blocking` holds back.
fn restarting(blocking: &[Work]) -> String {
    match blocking {
        [] => "it restarts onto the installed update once its work allows".into(),
        work => format!(
            "it restarts onto the installed update once this work ends: {}; {FORCE}",
            Work::names(work)
        ),
    }
}

impl Stranded {
    /// What the user reads once a Shoal of `protocol` found this daemon.
    fn message(&self, protocol: u32) -> String {
        let why = match self {
            Self::Service => {
                "its service starts an executable that no update replaced: run `shoal daemon install` with the installed Shoal"
            }
            Self::Foreground => "it runs in the foreground: restart it with the installed Shoal",
        };
        format!(
            "A newer Shoal on this machine, of protocol {protocol}, found the daemon on Shoal {} (protocol {}), which does not restart onto it, since {why}. Until then the daemon refuses that Shoal's commands, the agents' included",
            env!("CARGO_PKG_VERSION"),
            protocol::VERSION,
        )
    }
}

/// Tell the user, and the daemon's log, that this daemon waits for them.
async fn tell_user(manager: &Manager, message: String) {
    log!("{message}");
    (manager.coordination)
        .notify(manager, None, AlertKind::EnvironmentProblem, message)
        .await;
}

#[cfg(test)]
mod tests;
