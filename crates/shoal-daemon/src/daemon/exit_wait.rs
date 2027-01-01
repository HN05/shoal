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

const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// A refusal after this cuts nothing off, so a pass that may run longer, such
/// as a Git call within its own limit, needs no margin here.
pub(super) const PASSES_HUNG_AFTER: Duration = Duration::from_secs(300);

pub(super) async fn quiesce(manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
    // Checked first too, so a connected execution does not hold operations
    // off for a moment on every attempt while it runs.
    if cuts_off_executions(manager).await {
        return None;
    }
    let guard = manager.gates.try_quiesce()?;
    (!cuts_off_executions(manager).await).then_some(guard)
}

async fn cuts_off_executions(manager: &Manager) -> bool {
    match manager.agents.spaces_an_exit_cuts_off().await {
        Ok(spaces) => !spaces.is_empty(),
        Err(error) => {
            log!("executions an exit cuts off unreadable: {error:#}");
            true
        }
    }
}

pub(super) struct Quiet {
    quiescence: Option<ExitQuiescence>,
    _held_back: HeldBack,
}

impl Quiet {
    pub(super) fn release_operations(&mut self) {
        self.quiescence = None;
    }
}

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

async fn refuse_for_hung_passes(
    stream: &mut UnixStream,
    request_id: u64,
    exit: Exit,
) -> Result<()> {
    let waited = log::elapsed(PASSES_HUNG_AFTER);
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

#[derive(Default)]
pub(super) struct Passes {
    alone_since: Option<Instant>,
}

impl Passes {
    pub(super) fn hung(&mut self, running: &[Work], now: Instant) -> bool {
        self.alone_since = (running == [Work::Other]).then(|| self.alone_since.unwrap_or(now));
        (self.alone_since).is_some_and(|since| now.duration_since(since) >= PASSES_HUNG_AFTER)
    }
}

#[cfg(test)]
mod tests;
