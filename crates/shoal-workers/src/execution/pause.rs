//! An agent the daemon paused, and the wait for the daemon to restore it.
mod place;

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_selectors::Selector;
use std::{ffi::OsString, io::Write, path::PathBuf};

use anyhow::Result;
use rustix::process::Signal;

use shoal_protocol::agent_ends::{EndCause, EndingSignal, SessionEnd, SignalTarget};
use shoal_protocol::protocol::ScopeMemory;

use super::{link::Link, recovery, takeover};
use crate::{
    caller::Caller,
    config::permissions::PermissionsConfig,
    env::Environment,
    model::{ExecutionPlan, PortReservation, Protection},
    protocol::ExecutionEvent,
};
use place::Key;
pub(super) use place::Place;
use shoal_protocol::executions::Restorer;

/// How the wrapper continues after its agent paused.
pub(super) enum AfterPause {
    /// Report the stopped agent's exit code.
    Finish,
    /// As [`Self::Finish`], for an agent that continues in the place it
    /// waited in.
    Moved,
    /// The daemon resumed the agent: run `command` through `proxy`, from
    /// the same settings, with `ports`, taking the saved agent of `restores`
    /// once the restored child is registered, under `narrowing` when the
    /// daemon changed it.
    Restart {
        command: Vec<OsString>,
        proxy: Option<shoal_core::proxy::Proxy>,
        ports: Vec<PortReservation>,
        restores: Option<ExecutionId>,
        narrowing: Option<PermissionsConfig>,
    },
    /// The daemon resumed the agent, which `installed`, the binary an
    /// upgrade put in place of this wrapper's, restores as the daemon
    /// `saved` it, under `narrowing` when the daemon changed it.
    TakeOver {
        installed: PathBuf,
        saved: Option<Box<recovery::LastSession>>,
        narrowing: Option<PermissionsConfig>,
    },
}

/// How a paused agent restores: as its launch resolved the restore, or
/// with the command of its first launch, when that began a new session,
/// once the session it saved is gone.
pub(super) struct Restores<'a> {
    pub(super) recovery: &'a recovery::Recovery,
    pub(super) first_launch: Option<&'a [OsString]>,
}

/// Report the paused agent, with what its scope recorded of its `memory`,
/// then, when the daemon has this wrapper restore it, wait for that restore
/// as `restores` says.
pub(super) async fn pause_agent(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    restores: Restores<'_>,
    stop: &Halt,
    memory: Option<ScopeMemory>,
) -> Result<AfterPause> {
    let oom_killed = stop.killed_for_memory(memory);
    let stop = oom_killed.as_ref().unwrap_or(stop);
    if link.refusal().is_some() {
        return Ok(AfterPause::Finish);
    }
    let restorer = report_pause(link, stop, memory, caller.env).await?;
    let protection = match (restorer, stop.protection()) {
        (Some(Restorer::Wrapper), Some(protection)) => protection,
        (restorer, _) => {
            link.disarm();
            tell_stopped(plan, link.space_number(plan.space.number), stop, restorer);
            return Ok(AfterPause::Finish);
        }
    };
    let place = Place::show(&protection);
    await_restore(link, caller, plan, restores, stop, place).await
}

/// Tell the user that the agent stopped as `stop` says, and how it comes
/// back, as `restorer`, which the daemon decided, says; `None` when the
/// daemon could not say. The space is numbered `number` now.
fn tell_stopped(
    plan: &ExecutionPlan,
    number: SpaceNumber,
    stop: &Halt,
    restorer: Option<Restorer>,
) {
    let line = match restorer {
        Some(Restorer::Queue) => format!(
            "shoal: agent stopped{}; its restore waits in the agent queue",
            stop.stated_reason()
        ),
        // The number the link heard, not a lookup: a stopping daemon serves
        // no new connection, which would hold the pause past its deadline.
        _ => stop.manual_restore(&plan.space.id, number, &plan.id),
    };
    // The terminal may have closed with the session.
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Wait in `place` for the daemon to restore an agent protection stopped,
/// restarting it from its saved record when it resumes.
async fn await_restore(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    restores: Restores<'_>,
    stop: &Halt,
    mut place: Place,
) -> Result<AfterPause> {
    let waited = wait(link, &mut place).await?;
    // The terminal goes back to the restored agent, or to the shell.
    drop(place);
    match waited {
        Waited::Resume {
            ports,
            executable,
            narrowing,
            saved,
        } => {
            eprintln!("shoal: restoring agent session");
            if let Some(installed) = takeover::installed(link, executable) {
                return Ok(AfterPause::TakeOver {
                    installed,
                    saved,
                    narrowing,
                });
            }
            let restored = super::restore::Restoring {
                recovery: restores.recovery,
                plan,
                saved: saved.as_deref(),
                first_launch: restores.first_launch,
            };
            let (command, proxy) = super::restore::restore_command(restored, caller).await;
            Ok(AfterPause::Restart {
                command,
                proxy,
                ports,
                restores: saved.map(|saved| saved.execution),
                narrowing,
            })
        }
        Waited::Ended(ended) => {
            leave_to_queue(link, caller.env, plan, ended).await;
            Ok(AfterPause::Finish)
        }
        Waited::Cancelled {
            reason,
            removed,
            keep_place,
        } => {
            let cancelled = reason.map(|reason| format!(": {reason}"));
            eprintln!(
                "shoal: agent stopped{}; automatic restore cancelled{}; {}",
                stop.stated_reason(),
                cancelled.unwrap_or_default(),
                restore_steps(
                    &plan.space.id,
                    link.space_number(plan.space.number),
                    &plan.id,
                    removed
                )
            );
            Ok(match keep_place {
                true => AfterPause::Moved,
                false => AfterPause::Finish,
            })
        }
    }
}

/// Leave the restore of the agent this wrapper waited for, whose session
/// `ended`, to the agent queue, which starts it in a new place once this
/// execution has ended, as for an agent whose session ends while it runs.
async fn leave_to_queue(link: &mut Link, env: &Environment, plan: &ExecutionPlan, ended: Halt) {
    link.disarm();
    let environment = crate::terminal::start_environment(env);
    let restorer = match link.send(&ExecutionEvent::WaitEnded { environment }).await {
        Ok(()) => saved_answer(link).await,
        Err(error) => Err(error),
    };
    let restorer = restorer.unwrap_or_else(|error| {
        // The terminal may have closed with the session.
        let _ = writeln!(
            std::io::stderr(),
            "warning: cannot leave the agent's restore to the agent queue: {error:#}"
        );
        None
    });
    tell_stopped(plan, link.space_number(plan.space.number), &ended, restorer);
}

/// Tell the daemon the agent paused as `stop` says, with what its scope
/// recorded of its `memory`, and return what the daemon has restore it,
/// `None` when it did not say. A stop by protection, whose restore may wait
/// here, keeps the link armed to reattach meanwhile; otherwise the daemon
/// may forget the stopped child.
async fn report_pause(
    link: &mut Link,
    stop: &Halt,
    memory: Option<ScopeMemory>,
    env: &Environment,
) -> Result<Option<Restorer>> {
    match stop.protection() {
        Some(protection) => link.await_restore(protection),
        None => link.disarm(),
    }
    let environment = crate::terminal::start_environment(env);
    (link.send(&ExecutionEvent::Paused {
        memory,
        ended: stop.session_end(),
        closed: stop.closed(),
        environment,
    }))
    .await?;
    Ok(saved_answer(link).await.unwrap_or_else(|error| {
        eprintln!("warning: the daemon did not say how the agent comes back: {error:#}");
        None
    }))
}

/// The daemon's answer to a pause it saved: what restores the agent. A
/// daemon that took the link over while it waited continues the wrapper's
/// wait for the restore.
async fn saved_answer(link: &mut Link) -> Result<Option<Restorer>> {
    use super::link::Received;
    loop {
        match link.recv().await? {
            Received::Control(crate::protocol::Control::Saved { restorer }) => {
                return Ok(Some(restorer));
            }
            Received::Detached => {}
            Received::Reattached => return Ok(Some(Restorer::Wrapper)),
            Received::Control(_) => anyhow::bail!("unexpected control before the pause was saved"),
        }
    }
}

/// Keep a stopped command for `shoal resume` to report.
pub(super) async fn record_stopped_command(
    link: &mut Link,
    plan: &ExecutionPlan,
    command: &[OsString],
    stop: &Halt,
) {
    // A lossy record would report a different command than the one stopped.
    let argv = (command.iter())
        .map(|arg| arg.to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| anyhow::anyhow!("an argument is not valid UTF-8"));
    let sent = match argv {
        Ok(argv) => {
            let report = shoal_ids::report_ids::ReportId::generate();
            let stopped = ExecutionEvent::CommandStopped { argv, report };
            report_stopped_command(link, &stopped).await
        }
        Err(error) => Err(error),
    };
    match sent {
        Ok(()) => eprintln!(
            "shoal: command stopped{}; shoal resume {} lists it",
            stop.stated_reason(),
            Selector::from(link.space_number(plan.space.number))
        ),
        Err(error) => eprintln!("warning: cannot record stopped command: {error:#}"),
    }
}

/// Send `report` until the daemon answers whether it kept it, again after
/// each reattach: a write an armed link lost to a disconnect returned no
/// error. The exchange waits for a restarting daemon as long as an exit
/// report does, far within the day the daemon keeps the report's ID.
async fn report_stopped_command(link: &mut Link, report: &ExecutionEvent) -> Result<()> {
    let answered = tokio::time::timeout(
        crate::protocol::timing::REATTACH_EXIT_TIMEOUT,
        kept_answer(link, report),
    );
    answered
        .await
        .map_err(|_| anyhow::anyhow!("the daemon did not come back to keep it"))?
}

async fn kept_answer(link: &mut Link, report: &ExecutionEvent) -> Result<()> {
    use super::link::Received;
    use crate::protocol::Control;
    link.send(report).await?;
    loop {
        match link.recv().await? {
            Received::Control(Control::CommandKept) => return Ok(()),
            Received::Control(Control::CommandNotKept { error }) => anyhow::bail!(error),
            Received::Detached => {}
            Received::Reattached => link.send(report).await?,
            Received::Control(_) => anyhow::bail!("unexpected control before the command was kept"),
        }
    }
}

/// Why the daemon stopped a command it expects to be restored.
#[derive(Debug)]
pub(super) enum Halt {
    /// Overload or disk space protection.
    Protection { protection: Protection },
    /// `shoal stop`, workspace removal, a daemon shutdown or a refused
    /// reattachment.
    Pause {
        cause: EndCause,
        /// The removal record of the removed workspace keeps the session.
        removed: bool,
        /// The agent continues in the place it ran in.
        keep_place: bool,
    },
    /// A signal ended the session the command ran in, as closing its
    /// terminal, logging out or shutting down does, or the OOM killer
    /// killed the agent: `cause` says which.
    Ended { cause: EndCause, end: SessionEnd },
    /// The daemon stopped it before the system shut down.
    Shutdown { cause: EndCause },
}

impl Halt {
    /// Whether the agent continues in the place it ran in.
    pub(super) fn keeps_place(&self) -> bool {
        matches!(
            self,
            Self::Pause {
                keep_place: true,
                ..
            }
        )
    }

    /// The protection the daemon restores the agent after.
    fn protection(&self) -> Option<Protection> {
        match self {
            Self::Protection { protection, .. } => Some(protection.clone()),
            Self::Pause { .. } | Self::Ended { .. } | Self::Shutdown { .. } => None,
        }
    }

    /// Why it stopped.
    fn cause(&self) -> &EndCause {
        match self {
            Self::Protection { protection, .. } => &protection.cause,
            Self::Pause { cause, .. } | Self::Ended { cause, .. } | Self::Shutdown { cause } => {
                cause
            }
        }
    }

    /// The halt for a session ended by `signal`, as [`Self::closing`] says
    /// once the host of the place the process that inherited `env` ran in
    /// tells whether a hangup closed it.
    pub(super) async fn ending(
        signal: Signal,
        reached: SignalTarget,
        env: &Environment,
    ) -> Option<Self> {
        let closed = signal == Signal::HUP && crate::terminal::place_closed(env).await;
        Self::closing(signal, reached, closed)
    }

    /// The halt for a session ended by `signal`, as [`Self::ended_by`] says,
    /// naming the close when the signal is the hangup of a place the user
    /// `closed`.
    fn closing(signal: Signal, reached: SignalTarget, closed: bool) -> Option<Self> {
        let mut halt = Self::ended_by(signal, reached)?;
        if signal == Signal::HUP
            && closed
            && let Self::Ended { cause, .. } = &mut halt
        {
            *cause = EndCause::PlaceClosed;
        }
        Some(halt)
    }

    /// Whether the user closed the place the agent ran in.
    fn closed(&self) -> bool {
        matches!(
            self,
            Self::Ended {
                cause: EndCause::PlaceClosed,
                ..
            }
        )
    }

    /// The halt for a session ended by `signal`, which `reached` the wrapper
    /// or ended the command before the wrapper's own arrived.
    pub(super) fn ended_by(signal: Signal, reached: SignalTarget) -> Option<Self> {
        let signal = match signal {
            Signal::HUP => EndingSignal::Hangup,
            Signal::TERM => EndingSignal::Terminate,
            _ => return None,
        };
        let end = SessionEnd { signal, reached };
        let cause = EndCause::Signal(end);
        Some(Self::Ended { cause, end })
    }

    /// The halt of an agent killed by a SIGKILL neither the wrapper nor the
    /// daemon sent.
    pub(super) fn killed() -> Self {
        let end = SessionEnd {
            signal: EndingSignal::Kill,
            reached: SignalTarget::Agent,
        };
        Self::Ended {
            cause: EndCause::Signal(end),
            end,
        }
    }

    /// This halt naming the OOM killer, for an agent killed while its scope
    /// counted an OOM kill in `memory`.
    fn killed_for_memory(&self, memory: Option<ScopeMemory>) -> Option<Self> {
        let Self::Ended { end, .. } = self else {
            return None;
        };
        let counted = memory.is_some_and(|memory| memory.oom_kills > 0);
        (end.signal == EndingSignal::Kill && counted).then_some(Self::Ended {
            cause: EndCause::OomKill,
            end: *end,
        })
    }

    /// The signal that ended the session, which the daemon did not send.
    fn session_end(&self) -> Option<SessionEnd> {
        match self {
            Self::Ended { end, .. } => Some(*end),
            Self::Protection { .. } | Self::Pause { .. } | Self::Shutdown { .. } => None,
        }
    }

    /// The cause for every line after the stop.
    fn stated_reason(&self) -> String {
        format!(": {}", self.cause())
    }

    /// The line for an agent of the space `workspace`, numbered `number`,
    /// that does not restore itself.
    fn manual_restore(
        &self,
        workspace: &SpaceId,
        number: SpaceNumber,
        execution: &ExecutionId,
    ) -> String {
        let condition = match self {
            Self::Protection { protection, .. } => format!("once {}, ", protection.wakes()),
            Self::Pause { .. } | Self::Ended { .. } | Self::Shutdown { .. } => String::new(),
        };
        format!(
            "shoal: agent stopped{}; {condition}{}",
            self.stated_reason(),
            restore_steps(
                workspace,
                number,
                execution,
                matches!(self, Self::Pause { removed: true, .. })
            )
        )
    }
}

/// How to restore the agent by hand: resume it in the workspace `workspace`,
/// numbered `number`, or when it was `removed`, restore the workspace by its
/// ID, since it loses its number, which restores its agent with it.
fn restore_steps(
    workspace: &SpaceId,
    number: SpaceNumber,
    execution: &ExecutionId,
    removed: bool,
) -> String {
    if removed {
        format!("restore with shoal restore {workspace}")
    } else {
        format!(
            "resume with shoal resume {number} --execution {execution}",
            number = Selector::from(number)
        )
    }
}

/// How a stopped agent's wait for automatic recovery ended.
#[derive(Debug)]
pub(super) enum Waited {
    Resume {
        ports: Vec<crate::model::PortReservation>,
        /// The binary the daemon runs, when it says.
        executable: Option<crate::fsutil::FileIdentity>,
        /// The narrowing the agent restores under, when the daemon changed it.
        narrowing: Option<crate::config::permissions::PermissionsConfig>,
        /// The agent as the daemon saved it.
        saved: Option<Box<recovery::LastSession>>,
    },
    /// The session the wrapper waited in ended, as `Halt::Ended` says, so
    /// the agent queue restores the agent elsewhere.
    Ended(Halt),
    /// The restore was cancelled, with the daemon's reason if it gave one.
    Cancelled {
        reason: Option<String>,
        /// Removal cancelled it, and the removal record keeps the agent.
        removed: bool,
        /// The agent continues in the place it waited in.
        keep_place: bool,
    },
}

impl Waited {
    fn cancelled(reason: impl Into<String>) -> Self {
        Self::Cancelled {
            reason: Some(reason.into()),
            removed: false,
            keep_place: false,
        }
    }
}

/// Wait in `place` for the daemon's verdict, or for its keys: Enter wakes the
/// agent, Ctrl-C stops waiting. A hangup or terminate ends the session it
/// waits in, which leaves the restore to the agent queue. While the daemon
/// restarts, the link reattaches and the next daemon continues the wait.
pub(super) async fn wait(link: &mut Link, place: &mut Place) -> Result<Waited> {
    use super::link::{Received, Refused};
    use crate::protocol::Control;
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let mut quit = signal(SignalKind::quit())?;
    let signalled = || Ok(Waited::cancelled("interrupted"));
    let ended = |signal| {
        Ok(Waited::Ended(
            Halt::ended_by(signal, SignalTarget::Wrapper).expect("a session signal"),
        ))
    };
    loop {
        tokio::select! {
            received = link.recv() => match received {
                Ok(Received::Detached | Received::Reattached) => {}
                Ok(Received::Control(Control::Resume { ports, executable, narrowing, saved })) => {
                    // The restored child reattaches once it is registered.
                    link.disarm();
                    return Ok(Waited::Resume { ports, executable, narrowing, saved });
                }
                Ok(Received::Control(Control::Stop { cause, removed, keep_place, .. })) => {
                    let reason = cause.map(|cause| cause.to_string());
                    return Ok(Waited::Cancelled { reason, removed, keep_place });
                }
                Ok(Received::Control(Control::RestoreWaits { issue })) => {
                    place.note(format!("the restore also waits until the agent's remaining processes exit: {issue}"));
                }
                Ok(Received::Control(_)) => anyhow::bail!("unexpected recovery control"),
                Err(error) if error.is::<Refused>() => {
                    return Ok(Waited::cancelled(error.to_string()));
                }
                Err(error) => return Err(error),
            },
            key = place.key() => match key {
                Key::Wake => wake_now(link, place).await,
                Key::Stop => return signalled(),
            },
            _ = interrupt.recv() => return signalled(),
            _ = terminate.recv() => return ended(Signal::TERM),
            _ = hangup.recv() => return ended(Signal::HUP),
            _ = quit.recv() => return signalled(),
        }
    }
}

/// Ask the daemon over `link` to start the agent's restore now, which only
/// this execution's wrapper can. `place` shows that the agent wakes, or why
/// the daemon cannot be asked. The restore ends the wait with `Resume`.
async fn wake_now(link: &mut Link, place: &mut Place) {
    place.waking();
    if let Err(error) = link.send(&ExecutionEvent::Wake).await {
        place.wake_unsent(&error);
    }
}

#[cfg(test)]
mod tests;
