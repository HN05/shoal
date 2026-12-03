//! An agent the daemon paused, and the wait for the daemon to restore it.
mod place;

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use std::{ffi::OsString, io::Write, path::PathBuf};

use anyhow::Result;

use shoal_protocol::agent_ends::{EndingSignal, SessionEnd, SignalTarget};
use shoal_protocol::protocol::ScopeMemory;

use super::{
    Mode,
    link::Link,
    recovery::{self, Restorer},
    takeover,
};
use crate::{
    caller::Caller,
    config::permissions::PermissionsConfig,
    env::Environment,
    model::{ExecutionPlan, PortReservation, Protection},
    paths::Paths,
    process,
    protocol::ExecutionEvent,
};
use place::Key;
pub(super) use place::Place;

/// How the wrapper continues after its agent paused.
pub(super) enum AfterPause {
    /// Report the stopped agent's exit code.
    Finish,
    /// As [`Self::Finish`], for an agent that continues in the place it
    /// waited in.
    Moved,
    /// The daemon resumed the agent: run `command` through `proxy`, from
    /// the same settings, with `ports`, consuming `record` once the restored
    /// child is registered, under `narrowing` when the daemon changed it.
    Restart {
        command: Vec<OsString>,
        proxy: Option<shoal_core::proxy::Proxy>,
        ports: Vec<PortReservation>,
        record: Option<PathBuf>,
        narrowing: Option<PermissionsConfig>,
    },
    /// The daemon resumed the agent, which `installed`, the binary an
    /// upgrade put in place of this wrapper's, restores from `record`,
    /// under `narrowing` when the daemon changed it.
    TakeOver {
        installed: PathBuf,
        record: Option<PathBuf>,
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

/// Save the paused agent's recovery record before reporting the pause, with
/// what its scope recorded of its `memory`, then, when protection stopped
/// it, wait for the daemon to restore it as `restores` says.
pub(super) async fn pause_agent(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    mode: &Mode,
    restores: Restores<'_>,
    stop: &Halt,
    memory: Option<ScopeMemory>,
) -> Result<AfterPause> {
    let paths = caller.paths;
    let recovery = restores.recovery;
    let oom_killed = stop.killed_for_memory(memory);
    let stop = oom_killed.as_ref().unwrap_or(stop);
    let automatic = recovery.automatic && stop.recovers();
    let restorer = restorer(recovery, stop, automatic, caller.env);
    let queued = matches!(restorer, Restorer::Queue(_));
    let saved = save_paused_agent((paths, caller.env), plan, mode, recovery, stop, restorer);
    match &saved {
        // The terminal may have closed with the session.
        Ok(_) if queued => {
            let _ = writeln!(
                std::io::stderr(),
                "shoal: agent stopped{}; its restore waits in the agent queue",
                stop.stated_reason()
            );
        }
        Ok(_) if !automatic => {
            // The plan's number, not a lookup: a stopping daemon serves no
            // new connection, which would hold the pause past its deadline.
            let restore = stop.manual_restore(&plan.space.id, plan.space.number, &plan.id);
            let _ = writeln!(std::io::stderr(), "{restore}");
        }
        Ok(_) => {}
        Err(error) => eprintln!("warning: cannot save recovery command: {error:#}"),
    }
    if link.refusal().is_some() {
        return Ok(AfterPause::Finish);
    }
    let awaited = stop.protection().filter(|_| automatic);
    report_pause(link, awaited.clone(), memory, stop.session_end()).await?;
    let Some(protection) = awaited else {
        return Ok(AfterPause::Finish);
    };
    let place = Place::show(&protection);
    await_restore(link, caller, plan, restores, stop, saved, place).await
}

/// Wait in `place` for the daemon to restore an agent protection stopped,
/// restarting it from its saved `record` when it resumes.
async fn await_restore(
    link: &mut Link,
    caller: Caller<'_>,
    plan: &ExecutionPlan,
    restores: Restores<'_>,
    stop: &Halt,
    record: Result<PathBuf>,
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
        } => {
            let record = record.ok();
            eprintln!("shoal: restoring agent session");
            if let Some(installed) = takeover::installed(link, executable) {
                return Ok(AfterPause::TakeOver {
                    installed,
                    record,
                    narrowing,
                });
            }
            let restored = super::restore::Restoring {
                recovery: restores.recovery,
                plan,
                record: record.as_deref(),
                first_launch: restores.first_launch,
            };
            let (command, proxy) = super::restore::restore_command(restored, caller).await;
            Ok(AfterPause::Restart {
                command,
                proxy,
                ports,
                record,
                narrowing,
            })
        }
        Waited::Ended(ended) => {
            leave_to_queue(caller, plan, ended, record.is_ok());
            Ok(AfterPause::Finish)
        }
        Waited::Cancelled {
            reason,
            removed,
            keep_place,
        } => {
            if record.is_ok() {
                let cancelled = reason.map(|reason| format!(": {reason}"));
                eprintln!(
                    "shoal: agent stopped{}; automatic restore cancelled{}; {}",
                    stop.stated_reason(),
                    cancelled.unwrap_or_default(),
                    restore_steps(&plan.space.id, plan.space.number, &plan.id, removed)
                );
            }
            Ok(match keep_place {
                true => AfterPause::Moved,
                false => AfterPause::Finish,
            })
        }
    }
}

/// Leave the restore of the agent this wrapper waited for, whose session
/// `ended`, to the agent queue. The queue starts it in a new place once
/// this execution has ended, as for an agent whose session ends while it
/// runs. Without a `saved` record there is nothing to restore.
fn leave_to_queue(caller: Caller<'_>, plan: &ExecutionPlan, ended: Halt, saved: bool) {
    let paths = caller.paths;
    if !saved {
        return;
    }
    let env = crate::terminal::start_environment(caller.env);
    let requested = recovery::request_restore(paths, &plan.space.id, &plan.id, &env);
    // The terminal may have closed with the session.
    let _ = match requested {
        Ok(()) => writeln!(
            std::io::stderr(),
            "shoal: agent stopped{}; its restore waits in the agent queue",
            ended.stated_reason()
        ),
        Err(error) => writeln!(
            std::io::stderr(),
            "warning: cannot queue the agent's restore: {error:#}"
        ),
    };
}

/// What restores the paused agent besides `shoal resume`. This wrapper does
/// when protection stopped the agent to restore it `automatic`ally. The
/// agent queue does when a signal ended its session or the system shut
/// down, and its restore needs no user, starting it as a start from the
/// terminal of this wrapper, which inherited `env`. Otherwise nothing does.
fn restorer(
    recovery: &recovery::Recovery,
    stop: &Halt,
    automatic: bool,
    env: &Environment,
) -> Restorer {
    if automatic {
        return this_wrapper().map_or(Restorer::User, Restorer::Wrapper);
    }
    match stop {
        Halt::Ended { .. } | Halt::Shutdown { .. } if recovery.automatic => {
            Restorer::Queue(crate::terminal::start_environment(env))
        }
        _ => Restorer::User,
    }
}

/// The recovery record of a paused agent, naming where it ran and what
/// restores it.
fn save_paused_agent(
    (paths, env): (&Paths, &Environment),
    plan: &ExecutionPlan,
    mode: &Mode,
    recovery: &recovery::Recovery,
    stop: &Halt,
    restorer: Restorer,
) -> Result<PathBuf> {
    recovery.save(
        paths,
        &plan.space.id,
        &plan.id,
        stop.saved_reason(),
        agent_place(mode, env),
        restorer,
    )
}

/// Save the recovery record of an agent before `stop`, the end of its session
/// or a system shutdown, stops it, as protection saves one before its stop:
/// either may kill this wrapper before the agent exits. Pausing the stopped
/// agent completes the record.
pub(super) fn save_ending_agent(
    (paths, env): (&Paths, &Environment),
    plan: &ExecutionPlan,
    mode: &Mode,
    recovery: Option<&recovery::Recovery>,
    stop: &Halt,
) {
    let Some(recovery) = recovery else {
        return;
    };
    let saved = recovery.save_stopping(
        paths,
        &plan.space.id,
        &plan.id,
        stop.saved_reason(),
        agent_place(mode, env),
        restorer(recovery, stop, recovery.automatic && stop.recovers(), env),
    );
    if let Err(error) = saved {
        // The terminal may have closed with the session.
        let _ = writeln!(
            std::io::stderr(),
            "warning: cannot save recovery command: {error:#}"
        );
    }
}

/// Where the agent runs, as the terminal host of this wrapper, which
/// inherited `env`, names it. A detached agent never ran in the launching
/// terminal.
fn agent_place(mode: &Mode, env: &Environment) -> Option<crate::sessions::Origin> {
    (!matches!(mode, Mode::Detached { .. }))
        .then(|| crate::terminal::current_origin(env))
        .flatten()
}

/// Tell the daemon the agent paused, with what its scope recorded of its
/// `memory` and the signal that `ended` its session. Awaiting a restore
/// keeps the link armed to reattach; otherwise the daemon may forget the
/// stopped child.
async fn report_pause(
    link: &mut Link,
    awaited: Option<Protection>,
    memory: Option<ScopeMemory>,
    ended: Option<SessionEnd>,
) -> Result<()> {
    match awaited {
        Some(protection) => link.await_restore(protection),
        None => link.disarm(),
    }
    link.send(&ExecutionEvent::Paused { memory, ended }).await
}

/// Keep a stopped command for `shoal resume` to report.
pub(super) fn record_stopped_command(
    paths: &Paths,
    plan: &ExecutionPlan,
    command: &[OsString],
    stop: &Halt,
) {
    match recovery::save_command(paths, &plan.space.id, &plan.id, command) {
        Ok(_) => eprintln!(
            "shoal: command stopped{}; shoal resume {} lists it",
            stop.stated_reason(),
            plan.space.number
        ),
        Err(error) => eprintln!("warning: cannot record stopped command: {error:#}"),
    }
}

/// This wrapper, as a recovery record names the one restoring its agent.
fn this_wrapper() -> Option<process::identity::Identity> {
    process::identity::capture(std::process::id())
        .ok()
        .flatten()
}

/// Why the daemon stopped a command it expects to be restored.
#[derive(Debug)]
pub(super) enum Halt {
    /// Overload or disk space protection; the reason is saved for `shoal resume`.
    Protection {
        recover: bool,
        reason: String,
        resumes_when: String,
    },
    /// `shoal stop`, workspace removal, a daemon shutdown or a refused
    /// reattachment; the reason is saved for `shoal resume`.
    Pause {
        reason: Option<String>,
        /// The removal record of the removed workspace keeps the session.
        removed: bool,
        /// The agent continues in the place it ran in.
        keep_place: bool,
    },
    /// A hangup or terminate signal ended the session the command ran in, as
    /// closing its terminal, logging out or shutting down does; the reason is
    /// saved for `shoal resume`.
    Ended {
        reason: &'static str,
        end: SessionEnd,
    },
    /// The daemon stopped it before the system shut down; the reason is
    /// saved for `shoal resume`.
    Shutdown { reason: Option<String> },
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

    fn recovers(&self) -> bool {
        matches!(self, Self::Protection { recover: true, .. })
    }

    /// The protection the daemon restores the agent after.
    fn protection(&self) -> Option<Protection> {
        match self {
            Self::Protection {
                reason,
                resumes_when,
                ..
            } => Some(Protection {
                reason: reason.clone(),
                resumes_when: resumes_when.clone(),
            }),
            Self::Pause { .. } | Self::Ended { .. } | Self::Shutdown { .. } => None,
        }
    }

    fn saved_reason(&self) -> Option<&str> {
        match self {
            Self::Protection { reason, .. } => Some(reason),
            Self::Ended { reason, .. } => Some(reason),
            Self::Shutdown { reason } | Self::Pause { reason, .. } => reason.as_deref(),
        }
    }

    /// The halt for a session ended by `signal`, which `reached` the wrapper
    /// or ended the command before the wrapper's own arrived.
    pub(super) fn ended_by(signal: i32, reached: SignalTarget) -> Option<Self> {
        let (reason, signal) = match signal {
            libc::SIGHUP => ("its terminal closed", EndingSignal::Hangup),
            libc::SIGTERM => ("its session was terminated", EndingSignal::Terminate),
            _ => return None,
        };
        let end = SessionEnd { signal, reached };
        Some(Self::Ended { reason, end })
    }

    /// The halt of an agent killed by a SIGKILL neither the wrapper nor the
    /// daemon sent.
    pub(super) fn killed() -> Self {
        let end = SessionEnd {
            signal: EndingSignal::Kill,
            reached: SignalTarget::Agent,
        };
        Self::Ended {
            reason: "it was killed",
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
            reason: recovery::OOM_REASON,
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
        match self {
            Self::Protection { reason, .. }
            | Self::Pause {
                reason: Some(reason),
                ..
            }
            | Self::Shutdown {
                reason: Some(reason),
            } => format!(": {reason}"),
            Self::Ended { reason, .. } => format!(": {reason}"),
            Self::Pause { reason: None, .. } | Self::Shutdown { reason: None } => String::new(),
        }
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
            Self::Protection { resumes_when, .. } => format!("once {resumes_when}, "),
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
        format!("resume with shoal resume {number} --execution {execution}")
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
                Ok(Received::Control(Control::Resume { ports, executable, narrowing })) => {
                    // The restored child reattaches once it is registered.
                    link.disarm();
                    return Ok(Waited::Resume { ports, executable, narrowing });
                }
                Ok(Received::Control(Control::Stop { reason, removed, keep_place })) => {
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
            _ = terminate.recv() => return ended(libc::SIGTERM),
            _ = hangup.recv() => return ended(libc::SIGHUP),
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
