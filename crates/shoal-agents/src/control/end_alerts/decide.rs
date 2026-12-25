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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpaceState {
    pub done: bool,
    pub waits: bool,
    pub since_restore: SinceRestore,
}

pub enum End<'a> {
    Stop(Stop<'a>),
    Exit(Exit<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    Restart,
    /// The space's blocked notice already told.
    Blocked,
    TurnRetry,
    BetweenTurns,
    MidTurn,
}

impl Stopped {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restore {
    Automatic,
    Unrecorded,
    NoResumeCommand,
    RecoveryDisabled,
}

impl Restore {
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

pub struct Stop<'a> {
    pub agent: &'a Agent,
    pub execution: &'a ExecutionId,
    pub space: &'a SpaceSelector,
    pub protection: &'a Protection,
    pub stopped: Stopped,
    pub restore: Restore,
    pub handoff_saved: bool,
}

pub struct Exit<'a> {
    pub agent: &'a Agent,
    pub space: SpaceNumber,
    pub worktree: bool,
    pub exit_code: Option<i32>,
    pub complete: bool,
    pub oom_kills: u64,
    pub stop: Option<StopEnd<'a>>,
    pub announced_removal: bool,
}

pub struct StopEnd<'a> {
    pub execution: &'a ExecutionId,
    pub cause: &'a EndCause,
    pub restore_cancelled: Option<&'a EndCause>,
    pub recovery_record: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: AlertKind,
    pub message: String,
}

/// Once the space is done its agent has nothing left to do, and the space's log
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

/// Shoal undoes on its own the stop of an agent that restores automatically and
/// waits for a turn retry, or was idle in a space that waits on something. One
/// whose last restore should have started a turn and did not still alerts.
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

fn idle_text(state: SpaceState) -> &'static str {
    match (state.since_restore, state.waits) {
        (SinceRestore::Turned, _) => "stopped idle with nothing that will restore it",
        (_, true) => "started no turn since it was restored",
        (_, false) => {
            "started no turn since it was restored, and stopped idle with nothing that will restore it"
        }
    }
}

/// The user talks to the agent of a space without a worktree and saw it end
/// cleanly.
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
