use shoal_protocol::agent_ends::EndCause;

use super::connection::{Ending, Execution};
use super::outcome::Exit;
use super::records::Records;
use crate::executions::ExecutionKind;
use crate::restarts::steps::RestartState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reported<'a> {
    Exit { exit: &'a Exit, stopped: bool },
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preparation {
    pub stop_survivors: bool,
    /// The end may queue the agent's failed restore again, which needs the
    /// queue's admission.
    pub admission: bool,
}

pub fn preparation(execution: &Execution, ending: &Ending, reported: Reported<'_>) -> Preparation {
    let exited = matches!(reported, Reported::Exit { .. });
    Preparation {
        // Setup instead fails on what it leaves running, and merge runs Git.
        stop_survivors: exited && execution.kind == ExecutionKind::Command,
        admission: exited && execution.agent && ending.resuming.is_some(),
    }
}

/// Read in the transaction that records the end, before it changes them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExitRecords {
    pub records: Records,
    pub space_done: bool,
    /// A space takes a queued restore once its worktree, if it has one, is ready.
    pub takes_restore: bool,
}

#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitDecision {
    pub end_restore: bool,
    pub discard_handoff: bool,
    pub session: Option<Session>,
    pub release_restore: bool,
    pub restore_failed: Option<FailedRestore>,
    pub end: Option<AgentEnd>,
    /// Whether its processes are proven stopped.
    pub acknowledge: Option<bool>,
    /// Whether the old wrapper's end is `finished`, verified, which the restart
    /// waits for.
    pub renew: Option<bool>,
    pub post_exit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    KeepLast,
    Forget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedRestore {
    pub exit: Exit,
    /// The restore's record stays, its space takes it, the execution's record
    /// is gone and no restart starts the agent instead.
    pub requeue: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEnd {
    pub kind: EndKind,
    pub code: Option<i32>,
    pub complete: bool,
    pub oom_kills: u64,
    pub stop: Option<ProtectionEnd>,
    pub announced_removal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndKind {
    Stopped { cause: Option<EndCause> },
    Exited { code: Option<i32> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionEnd {
    pub cause: EndCause,
    pub restore_cancelled: Option<EndCause>,
    pub recovery_record: bool,
}

pub fn exit(
    execution: &Execution,
    ending: &Ending,
    reported: Reported<'_>,
    complete: bool,
    records: &ExitRecords,
) -> ExitDecision {
    let (exit, stopped) = match reported {
        Reported::Exit { exit, stopped } => (Some(exit), stopped),
        Reported::Lost => (None, false),
    };
    let agent = execution.agent;
    let restart = records.records.restart.filter(|_| agent);
    let protection = records.records.protection().filter(|_| agent);
    let restarting = agent && records.records.restarting();
    let renewed = restart == Some(RestartState::Renewing);
    // A wrapper that finished before the agent it resumed started failed
    // to restore it, so its record stays the agent's.
    let failed_restore = exit.filter(|_| agent && ending.resuming.is_some());
    // A stop whose handoff the agent never took saved it for nothing.
    let discard_handoff =
        (protection.is_some() || restarting) && !ending.handoff_claimed && complete;
    let protection = protection.filter(|_| !discard_handoff);
    let session = exit.filter(|_| agent).map(|_| {
        let exited = ending.started && !stopped && failed_restore.is_none();
        // Its last session goes only with an unfinished assignment.
        match exited && !records.space_done {
            true => Session::KeepLast,
            false => Session::Forget,
        }
    });
    let restorable = records.records.saved.holds_agent() && !discard_handoff;
    let restore_failed = failed_restore.map(|exit| FailedRestore {
        exit: exit.clone(),
        // A restart that goes on in a new wrapper restores the agent
        // itself.
        requeue: restorable && records.takes_restore && complete && !renewed,
    });
    let requeued = restore_failed.as_ref().is_some_and(|failed| failed.requeue);
    let code = exit.map(|exit| exit.code);
    let end = (agent && !requeued && !renewed).then(|| AgentEnd {
        kind: match stopped {
            true => EndKind::Stopped {
                cause: ending.stop_cause.clone(),
            },
            false => EndKind::Exited { code },
        },
        code,
        complete,
        oom_kills: ending.memory.last().map_or(0, |memory| memory.oom_kills),
        stop: protection.map(|protection| ProtectionEnd {
            cause: protection.cause,
            restore_cancelled: ending.restore_cancelled.clone(),
            recovery_record: restorable && session != Some(Session::KeepLast),
        }),
        announced_removal: (records.records.stop_request())
            .is_some_and(|stop| stop.announces_removal()),
    });
    ExitDecision {
        // A restore ends when its wrapper finishes. One that lost its
        // connection keeps its place: its wrapper reattaches, or once its
        // execution ends the daemon starts its agent elsewhere.
        end_restore: agent && exit.is_some(),
        discard_handoff,
        session,
        release_restore: failed_restore.is_some(),
        restore_failed,
        end,
        acknowledge: exit.map(|_| complete),
        renew: renewed.then_some(exit.is_some() && complete),
        // A restart that continues in a new wrapper did not exit.
        post_exit: agent && !renewed,
    }
}
