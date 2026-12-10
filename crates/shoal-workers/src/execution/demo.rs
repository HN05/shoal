//! A demo's runs: its wrapper runs the command again whenever it exits.
use anyhow::{Context, Result, bail};
use backon::ExponentialBuilder;
use shoal_protocol::demos::{Launch, Preset};
use shoal_retry::Delays;
use tokio::{
    signal::unix::{SignalKind, signal},
    time::{Duration, sleep, timeout},
};

use super::link::{Link, Received};
use crate::protocol::{Control, ExecutionEvent};

/// A run at least this long counts as having started properly.
const SETTLED: Duration = Duration::from_secs(10);
/// A hang guard for the daemon's answer, which waits for proof that the
/// exited run's processes stopped.
const RELEASE_LIMIT: Duration = Duration::from_secs(60);

/// Show where a serving demo listens in its place, so the terminal showing
/// it offers the link, which a Rex app on another device opens through a
/// forward.
pub(super) fn announce(launch: &Launch) {
    if let Some(line) = announcement(launch) {
        eprintln!("{line}");
    }
}

/// The line `announce` shows: none for a demo that serves nothing or that its
/// `open` command opens instead.
fn announcement(launch: &Launch) -> Option<String> {
    if launch.open.is_some() || !launch.preset.is_some_and(Preset::serves) {
        return None;
    }
    let location = launch.location()?;
    Some(format!("shoal: demo {} serves at {location}", launch.name))
}

/// The delays before restarting a command that exits quickly.
fn restart_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
}

/// The delay before the next restart.
#[derive(Debug)]
pub(super) struct Restarts {
    delays: Delays,
}

impl Default for Restarts {
    fn default() -> Self {
        Self {
            delays: Delays::new(restart_delays()),
        }
    }
}

impl Restarts {
    /// The wait before restarting a command that ran for `ran`: none after a
    /// settled run, otherwise one that grows with each quick exit.
    pub(super) fn after(&mut self, ran: Duration) -> Duration {
        if ran >= SETTLED {
            self.delays.reset();
            return Duration::ZERO;
        }
        self.delays.take()
    }
}

/// Prepare the next run after the child exited: wait `delay`, then have the
/// daemon release the child and check the worktree, so the check holds when
/// the next run starts. Returns why the demo stopped instead when a stop
/// comes first or the daemon refuses the next run.
pub(super) async fn next_run(link: &mut Link, delay: Duration) -> Result<Option<String>> {
    if let Some(reason) = await_restart(link, delay).await? {
        return Ok(Some(reason));
    }
    release_child(link).await
}

/// Report the exited child until the daemon answers, telling a restarted
/// daemon again, since it may have gone before the report arrived. From the
/// report until the next run registers, a reattachment says the daemon may
/// have forgotten the child.
async fn release_child(link: &mut Link) -> Result<Option<String>> {
    link.between_runs();
    loop {
        if !link.is_attached() {
            super::completion::await_reattachment(link).await?;
        }
        link.send(&ExecutionEvent::ChildExited).await?;
        let answer = async {
            loop {
                match link.recv().await? {
                    Received::Control(Control::ChildReleased) => return Ok(Some(None)),
                    Received::Control(control) => {
                        if let Some(reason) = stop_reason(control) {
                            return Ok(Some(Some(reason)));
                        }
                    }
                    Received::Detached | Received::Reattached => {
                        return Ok::<_, anyhow::Error>(None);
                    }
                }
            }
        };
        let answered = timeout(RELEASE_LIMIT, answer)
            .await
            .context("the daemon did not release the demo's exited run")??;
        if let Some(outcome) = answered {
            return Ok(outcome);
        }
    }
}

/// Why `control` stops the demo, as the wrapper prints it; none for a
/// control that stops nothing.
fn stop_reason(control: Control) -> Option<String> {
    match control {
        Control::Stop { cause, .. } => {
            Some(cause.map_or_else(|| "stopped".into(), |cause| cause.to_string()))
        }
        Control::Pause { cause, .. } => Some(cause.to_string()),
        Control::OverloadStop { protection, .. } => Some(protection.cause.to_string()),
        _ => None,
    }
}

/// Wait `delay` before the restart, returning why the demo stopped instead
/// when the daemon or a signal ends it first.
async fn await_restart(link: &mut Link, delay: Duration) -> Result<Option<String>> {
    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let wait = sleep(delay);
    tokio::pin!(wait);
    loop {
        tokio::select! {
            () = &mut wait => return Ok(None),
            _ = hangup.recv() => return Ok(Some("its terminal closed".into())),
            _ = terminate.recv() => return Ok(Some("its session was terminated".into())),
            _ = interrupt.recv() => return Ok(Some("interrupted".into())),
            received = link.recv() => match received? {
                Received::Detached | Received::Reattached => {}
                Received::Control(control) => match stop_reason(control) {
                    Some(reason) => return Ok(Some(reason)),
                    None => bail!("unexpected execution control"),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests;
