//! Whether an agent's stop or exit alerts its coordinator, or the user
//! without one, and what the alert says, decided from values its caller
//! read. `docs/reference/alerts.md` says which stops and exits alert.
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use crate::agent::Agent;
use crate::control::ProtectionExt as _;
use crate::first_turns::SinceRestore;
use crate::model::Protection;

/// What the space of an agent that stopped or exited records then.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpaceState {
    /// Its work is done, so its agent has nothing left to do.
    pub done: bool,
    /// It waits on something that restores an asleep agent, such as an open
    /// PR it watches or a space below it with an agent.
    pub waits: bool,
    pub since_restore: SinceRestore,
}

/// An agent's stop or exit.
pub enum End<'a> {
    Stop(Stop<'a>),
    Exit(Exit<'a>),
}

/// What a protection stop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// `shoal restart`, which starts the agent again at once.
    Restart,
    /// Its turn ended while its space was blocked, which the space's
    /// blocked notice already told.
    Blocked,
    /// Its turn failed, and it waits for the retry.
    TurnRetry,
    /// It was idle between turns, with nothing to do until an update.
    BetweenTurns,
    /// It was in a turn, which load or disk space cut off.
    MidTurn,
}

impl Stopped {
    /// What a stop for `cause` ended, of an agent stopped `between_turns`
    /// or in a turn.
    pub fn of(cause: &EndCause, between_turns: bool) -> Self {
        match cause {
            EndCause::Restart => Self::Restart,
            EndCause::Blocked => Self::Blocked,
            EndCause::RateLimited | EndCause::TurnRetry => Self::TurnRetry,
            EndCause::IdleSleep | EndCause::MakingRoom => Self::BetweenTurns,
            _ if between_turns => Self::BetweenTurns,
            _ => Self::MidTurn,
        }
    }
}

/// How a stopped agent comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restore {
    /// On its own, once what its stop waits for arrives.
    Automatic,
    /// Only by `shoal resume`: the store could not record its stop.
    Unrecorded,
    /// Only by hand: its AI tool has no resume command.
    NoResumeCommand,
    /// Only by `shoal resume`: `[overload.recovery]` is off for a load stop.
    RecoveryDisabled,
}

impl Restore {
    /// How an agent whose recorded stop is `protection` comes back: by
    /// itself when its tool can `resume` a session or Shoal put it to sleep,
    /// and, for a stop that follows it, the overload policy's `recovery` is on.
    pub fn of(protection: &Protection, resume: bool, recovery: bool) -> Self {
        if !resume && protection.cause != EndCause::IdleSleep {
            Self::NoResumeCommand
        } else if protection.follows_overload_recovery() && !recovery {
            Self::RecoveryDisabled
        } else {
            Self::Automatic
        }
    }
}

/// A protection stop of an agent.
pub struct Stop<'a> {
    pub agent: &'a Agent,
    pub execution: &'a ExecutionId,
    /// What the alert selects the space by.
    pub space: &'a SpaceSelector,
    pub protection: &'a Protection,
    pub stopped: Stopped,
    pub restore: Restore,
    pub handoff_saved: bool,
}

/// The end of an agent's execution.
pub struct Exit<'a> {
    pub agent: &'a Agent,
    pub space: SpaceNumber,
    /// Whether its space has a worktree.
    pub worktree: bool,
    /// `None` when the agent disconnected without reporting one.
    pub exit_code: Option<i32>,
    /// Whether its processes are proven stopped.
    pub complete: bool,
    /// What the kernel's OOM killer killed in its scope.
    pub oom_kills: u64,
    /// The protection stop it ended after, if one did.
    pub stop: Option<StopEnd<'a>>,
    /// A removal Shoal announces asked it to stop.
    pub announced_removal: bool,
}

/// The protection stop an execution ended after.
pub struct StopEnd<'a> {
    pub execution: &'a ExecutionId,
    pub cause: &'a EndCause,
    /// Why Shoal cancelled its automatic restore on its own, if it did.
    pub restore_cancelled: Option<&'a EndCause>,
    /// Whether its recovery record is saved, which `shoal resume` restores.
    pub recovery_record: bool,
}

/// An alert to send.
#[derive(Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: AlertKind,
    pub message: String,
}

/// The alert that `end`, in a space in `state`, sends, if any. Once the
/// space is done its agent has nothing left to do, and the space's log
/// records every end, so none alerts.
pub fn alert(end: &End<'_>, state: SpaceState) -> Option<Alert> {
    if state.done {
        return None;
    }
    match end {
        End::Stop(stop) => stop_alert(stop, state),
        End::Exit(exit) => exit_alert(exit),
    }
}

/// A stop alerts unless Shoal undoes it on its own: an agent that restores
/// automatically and waits for a turn retry, or was idle in a space that
/// waits on something, unless its last restore should have started a turn and
/// did not. A restart and a blocked space never alert.
fn stop_alert(stop: &Stop<'_>, state: SpaceState) -> Option<Alert> {
    let quiet = match stop.stopped {
        Stopped::Restart | Stopped::Blocked => true,
        _ if stop.restore != Restore::Automatic => false,
        Stopped::TurnRetry => true,
        Stopped::BetweenTurns => state.waits && state.since_restore != SinceRestore::MissedTurn,
        Stopped::MidTurn => false,
    };
    (!quiet).then(|| Alert {
        kind: AlertKind::AgentStopped,
        message: stop_text(stop, state),
    })
}

fn stop_text(stop: &Stop<'_>, state: SpaceState) -> String {
    let Stop {
        agent,
        execution,
        space,
        protection,
        ..
    } = stop;
    let recovery = match stop.restore {
        Restore::Unrecorded => {
            "its stop could not be recorded, so it has no automatic restore".into()
        }
        Restore::NoResumeCommand => "automatic recovery unavailable: configure [agents.profiles.<name>] resume_command with a session restore command".into(),
        Restore::RecoveryDisabled => {
            "automatic recovery disabled by machine.overload.recovery.enabled".into()
        }
        Restore::Automatic if stop.stopped == Stopped::BetweenTurns => format!(
            "it {}; automatic session restore waits until {}",
            idle_text(state),
            protection.wakes()
        ),
        Restore::Automatic => format!(
            "automatic session restore waits until {}",
            protection.wakes()
        ),
    };
    let handoff = match stop.handoff_saved || stop.restore == Restore::Unrecorded {
        true => "",
        false => "; recovery handoff could not be saved; run shoal stop if the wrapper exits",
    };
    format!(
        "Stopping {agent}: {}; {recovery}; after the wrapper exits, resume with shoal resume {space} --execution {execution}{handoff}; workspace and resource leases retained",
        protection.cause
    )
}

/// How an agent that stopped idle, in a space in `state`, ended.
fn idle_text(state: SpaceState) -> &'static str {
    match (state.since_restore, state.waits) {
        (SinceRestore::Turned, _) => "stopped idle with nothing that will restore it",
        (_, true) => "started no turn since it was restored",
        (_, false) => {
            "started no turn since it was restored, and stopped idle with nothing that will restore it"
        }
    }
}

/// An exit alerts, but a clean one in a space without a worktree, whose
/// agent the user talks to and saw end, and one a removal Shoal announces
/// asked for.
fn exit_alert(exit: &Exit<'_>) -> Option<Alert> {
    let clean = exit.stop.is_none() && exit.complete && exit.exit_code.is_some();
    if exit.announced_removal || (clean && exit.oom_kills == 0 && !exit.worktree) {
        return None;
    }
    Some(Alert {
        kind: AlertKind::AgentExited,
        message: exit_text(exit),
    })
}

fn exit_text(exit: &Exit<'_>) -> String {
    let Exit { agent, space, .. } = exit;
    let message = match &exit.stop {
        Some(stop) => stopped_text(exit, stop),
        None => match exit.exit_code {
            Some(code) if exit.complete => format!("{agent} exited with code {code}"),
            Some(code) => format!(
                "{agent} exited with code {code}, leaving processes behind; stop them with shoal stop {space}",
                space = Selector::from(space)
            ),
            None => format!(
                "{agent} disconnected without reporting; stop what remains of it with shoal stop {space}",
                space = Selector::from(space)
            ),
        },
    };
    match exit.oom_kills {
        0 => message,
        kills => {
            format!("{message}; the kernel's OOM killer killed {kills} of its processes for memory")
        }
    }
}

/// What an exit after the protection `stop` says.
fn stopped_text(exit: &Exit<'_>, stop: &StopEnd<'_>) -> String {
    let Exit { agent, space, .. } = exit;
    let status = exit.exit_code.map_or_else(
        || "without an exit code".into(),
        |code| format!("with code {code}"),
    );
    let recovery = match stop.recovery_record {
        true => format!("resume with shoal resume {space} --execution {}", stop.execution, space = Selector::from(space)),
        false => "recovery record unavailable; inspect the workspace and relaunch the agent's saved session".into(),
    };
    let reconcile = match exit.complete {
        true => "",
        false => {
            "; its processes are not proven stopped, so the execution stays unknown until they exit or shoal stop stops them"
        }
    };
    let cancelled = (stop.restore_cancelled)
        .map(|why| format!("; its automatic restore was cancelled: {why}"))
        .unwrap_or_default();
    format!(
        "{agent} stopped after {} ({status}){cancelled}; {recovery}{reconcile}; space and resource leases retained",
        stop.cause
    )
}

#[cfg(test)]
mod tests;
