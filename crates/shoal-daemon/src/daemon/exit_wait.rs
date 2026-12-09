//! Exiting once nothing the exit would cut off runs, as an update's restart
//! and an exit that waits do. `docs/design/daemon.md` says which work
//! reattaches to the next daemon.
mod work;

use std::time::Duration;

use anyhow::Result;
use tokio::{net::UnixStream, sync::OwnedRwLockWriteGuard, time::Instant};

use super::{
    Manager, answer,
    gates::{ExitQuiescence, HeldBack},
};
use crate::daemon::log;
use crate::protocol::{self, Body, ErrorCode, Exit, ExitWhen, Response, Work};

/// How often an exit that waits looks again at the work in progress.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// How long an exit waits when nothing but requests and background passes
/// runs, before it refuses and names `--force`, so a command never waits
/// forever on ones that hung, as on a claim nobody releases. The refusal
/// cuts nothing off, so a pass that may run longer, such as a Git call
/// within its own limit, needs no margin here.
pub(super) const HUNG_PASSES: Duration = Duration::from_secs(300);

/// Background operations held off, when none is in progress and the exit
/// would cut off no connected execution, as their records say. Admission is
/// paused in the server while checking. Background readers cover requests,
/// hooks and mutations; execution connections hold one only while their
/// execution changes or their wrapper cannot reattach.
pub(super) async fn quiesce(manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
    // Checked first too, so a connected execution does not hold operations
    // off for a moment on every attempt while it runs.
    if cuts_off_executions(manager).await {
        return None;
    }
    let guard = manager.gates.try_quiesce()?;
    (!cuts_off_executions(manager).await).then_some(guard)
}

/// Whether the exit would cut off a connected execution. Records that
/// cannot be read hold the exit back, as such an execution does.
async fn cuts_off_executions(manager: &Manager) -> bool {
    match manager.agents.spaces_an_exit_cuts_off().await {
        Ok(spaces) => !spaces.is_empty(),
        Err(error) => {
            log!("executions an exit cuts off unreadable: {error:#}");
            true
        }
    }
}

/// A daemon ready to exit: nothing its exit would cut off runs, and nothing
/// new starts until it has exited.
pub(super) struct Quiet {
    quiescence: Option<ExitQuiescence>,
    _held_back: HeldBack,
}

impl Quiet {
    /// Let operations run again, still holding back new work, once the
    /// daemon accepts no more requests.
    pub(super) fn release_operations(&mut self) {
        self.quiescence = None;
    }
}

/// Hold back new work and wait until nothing an exit would cut off runs,
/// sending the client of request `request_id` on `stream` the work that
/// runs each time it changes. `None` once the client hung up, or once work
/// other than requests and background passes runs and `when` refuses to
/// wait for it, or once requests and background passes alone have run for
/// [`HUNG_PASSES`], which it tells the client as an error.
pub(super) async fn wait(
    manager: &Manager,
    stream: &mut UnixStream,
    request_id: u64,
    exit: Exit,
    when: ExitWhen,
) -> Result<Option<Quiet>> {
    let held_back = manager.gates.hold_back(exit);
    let (mut reported, mut passes) = (None, Passes::default());
    loop {
        if let Some(quiescence) = quiesce(manager).await {
            return Ok(Some(Quiet {
                quiescence: Some(manager.gates.keep_for_exit(quiescence)),
                _held_back: held_back,
            }));
        }
        let running = manager.work_an_exit_cuts_off().await?;
        if passes.hung(&running, Instant::now()) {
            refuse_for_hung_passes(stream, request_id, exit).await?;
            return Ok(None);
        }
        if reported.as_ref() != Some(&running) {
            let response = Response::new(request_id, Body::ExitWaits(running.clone()));
            protocol::write(stream, &response).await?;
            if when == ExitWhen::IfIdle && Work::refuses_idle_exit(&running) {
                return Ok(None);
            }
            reported = Some(running);
        }
        tokio::select! {
            () = tokio::time::sleep(POLL_INTERVAL) => {}
            () = answer::hangup(stream) => return Ok(None),
        }
    }
}

/// Tell the client of request `request_id` that the exit stopped waiting
/// for requests and background passes that may have hung, and how to cut
/// them off.
async fn refuse_for_hung_passes(
    stream: &mut UnixStream,
    request_id: u64,
    exit: Exit,
) -> Result<()> {
    let waited = log::elapsed(HUNG_PASSES);
    log!("exit refused: requests or background passes still running after {waited}");
    let command = match exit {
        Exit::Stop => "shoal daemon stop",
        Exit::Restart => "shoal daemon restart",
    };
    let message = format!(
        "requests or background passes have run for {waited} without ending and may hang; `{command} --force` cuts them off"
    );
    let body = Body::error(ErrorCode::OperationFailed, message);
    protocol::write(stream, &Response::new(request_id, body)).await
}

/// Since when the work an exit waits for has been requests and background
/// passes alone, which end on their own unless they hung.
#[derive(Default)]
pub(super) struct Passes {
    alone_since: Option<Instant>,
}

impl Passes {
    /// Whether `running`, at `now`, and the work before it have been
    /// requests and background passes alone for [`HUNG_PASSES`], so they
    /// may have hung.
    pub(super) fn hung(&mut self, running: &[Work], now: Instant) -> bool {
        self.alone_since = (running == [Work::Other]).then(|| self.alone_since.unwrap_or(now));
        (self.alone_since).is_some_and(|since| now.duration_since(since) >= HUNG_PASSES)
    }
}

#[cfg(test)]
mod tests;
