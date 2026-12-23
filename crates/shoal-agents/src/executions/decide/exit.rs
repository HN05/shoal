//! What an execution's end leaves, once its wrapper reported it or its
//! connection failed: whether its agent stopped, exited or failed its
//! restore, and which records and follow-ups that end makes. The
//! connection's `finish` applies it in one transaction.
use shoal_protocol::agent_ends::EndCause;

use super::connection::{Ending, Execution};
use super::outcome::Exit;
use super::records::Records;
use crate::executions::ExecutionKind;
use crate::restarts::steps::RestartState;

/// How the connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reported<'a> {
    /// The wrapper reported `exit`, which ends its agent for a stop when
    /// `stopped`.
    Exit { exit: &'a Exit, stopped: bool },
    /// The connection failed before the wrapper reported its exit.
    Lost,
}

/// What the daemon does before it records the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preparation {
    /// Stop what the command left running before the scan that verifies
    /// its end.
    pub stop_survivors: bool,
    /// Hold the agent queue's admission while the end is recorded, since
    /// it may queue the agent's failed restore again.
    pub admission: bool,
}

/// What the end of `execution`, which `reported` ended at `ending`, needs
/// before its record.
pub fn preparation(execution: &Execution, ending: &Ending, reported: Reported<'_>) -> Preparation {
    let exited = matches!(reported, Reported::Exit { .. });
    Preparation {
        // Setup instead fails on what it leaves running, and merge runs Git.
        stop_survivors: exited && execution.kind == ExecutionKind::Command,
        admission: exited && execution.agent && ending.resuming.is_some(),
    }
}

/// What the execution's records held as its end was recorded, read in that
/// transaction before it changes them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExitRecords {
    pub records: Records,
    /// `shoal done` recorded the space's work complete.
    pub space_done: bool,
    /// The space takes a queued restore: a ready workspace or a chat.
    pub takes_restore: bool,
}

/// What the end of an execution records and does.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitDecision {
    /// Take the agent's restore out of the agent queue: its wrapper
    /// finished.
    pub end_restore: bool,
    /// Forget the handoff a stop saved, which the agent never took.
    pub discard_handoff: bool,
    /// What becomes of the agent's reported session.
    pub session: Option<Session>,
    /// Release the claim the restore in this wrapper took on the agent's
    /// record, since the restore never started.
    pub release_restore: bool,
    /// The restore in this wrapper failed: record that, and queue it again
    /// when `requeue`.
    pub restore_failed: Option<FailedRestore>,
    /// The agent's stop or exit, which the space's log records and an
    /// alert may report.
    pub end: Option<AgentEnd>,
    /// Acknowledge the wrapper's report, telling it whether its processes
    /// are proven stopped.
    pub acknowledge: Option<bool>,
    /// Start the agent in a new wrapper for its restart, which goes on only
    /// once its old wrapper's end is `finished`, verified.
    pub renew: Option<bool>,
    /// Checkpoint the workspace and run the space's exit hook.
    pub post_exit: bool,
}

/// What becomes of an agent's reported session as its execution ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Session {
    /// Keep it as one of the space's last sessions, for `shoal resume`.
    KeepLast,
    /// Forget it.
    Forget,
}

/// A restore in the wrapper that ended before its agent started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedRestore {
    /// The wrapper's exit code and error.
    pub exit: Exit,
    /// Queue the restore again: its record stays, its space takes it, the
    /// execution's record is gone and no restart starts the agent instead.
    pub requeue: bool,
}

/// How an agent ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEnd {
    pub kind: EndKind,
    /// The exit code the wrapper reported, which the alert reads even for
    /// a stop.
    pub code: Option<i32>,
    /// Whether its processes are proven stopped.
    pub complete: bool,
    /// What the kernel's OOM killer killed in its scope.
    pub oom_kills: u64,
    /// The protection stop it ended after, whose restore it awaited.
    pub stop: Option<ProtectionEnd>,
    /// A removal Shoal announces asked it to stop, whether it ended for that
    /// stop or exited before the stop reached it.
    pub announced_removal: bool,
}

/// Whether an agent stopped or exited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndKind {
    /// A stop ended it, for `cause`, and its event records no exit code.
    Stopped { cause: Option<EndCause> },
    /// It exited on its own with `code`, none when the connection failed.
    Exited { code: Option<i32> },
}

/// The protection stop an agent ended after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionEnd {
    pub cause: EndCause,
    /// Why Shoal cancelled its automatic restore on its own, if it did.
    pub restore_cancelled: Option<EndCause>,
    /// Its recovery record stays, which `shoal resume` restores.
    pub recovery_record: bool,
}

/// What the end of `execution`, which `reported` ended at `ending`, records
/// and does, once the scan found its processes `complete`, gone, or not,
/// and given what `records` held.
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
