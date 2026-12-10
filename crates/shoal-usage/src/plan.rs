//! Which sessions of a space a reading takes, and what it completes of
//! each, as `docs/design/usage.md` describes.
use std::{collections::BTreeMap, path::PathBuf};

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::transcripts::ReportedSession;
use shoal_time::UnixTime;

/// What asks for a reading of a space's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The turn of the agent `execution` runs ended at `ended`; without an
    /// execution, the turn of the space's current agent.
    TurnEnded {
        execution: Option<ExecutionId>,
        ended: UnixTime,
    },
    /// The agent `execution` ran ended.
    Exited { execution: ExecutionId },
    /// The daemon started, and reads what an earlier one left unread.
    Started,
}

/// What a reading completes of one session once it read the bytes its
/// tool appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Its agent's turn goes on: the responses still open wait.
    Read,
    /// Its agent's turn ended at `ended`, so no report follows the
    /// responses reported by then.
    Settle { ended: UnixTime },
    /// Its agent ended, so nothing follows.
    Finish,
}

/// What a reading `cause` asks for does with `session`; none where it
/// leaves the session alone. A reading at startup takes a session only
/// while it holds bytes no reading read, which `unread` tells.
pub(crate) fn step(cause: &Cause, session: &ReportedSession, unread: bool) -> Option<Step> {
    let ran = |execution: &ExecutionId| session.execution.as_ref() == Some(execution);
    match cause {
        Cause::TurnEnded { execution, ended } => match execution {
            Some(execution) => ran(execution),
            None => session.current,
        }
        .then_some(Step::Settle { ended: *ended }),
        Cause::Exited { execution } => ran(execution).then_some(Step::Finish),
        Cause::Started if !unread => None,
        Cause::Started if session.current => Some(Step::Read),
        Cause::Started => Some(Step::Finish),
    }
}

/// Whether a reading `cause` asks for may take `session`, before its
/// files are looked at.
pub(crate) fn concerns(cause: &Cause, session: &ReportedSession) -> bool {
    step(cause, session, true).is_some()
}

/// What a reading `cause` asks for does with a session it keeps in memory
/// that the space no longer reports, which the agent `execution` ran: an
/// agent whose space is done forgets its session as it ends.
pub(crate) fn unreported_step(cause: &Cause, execution: &ExecutionId) -> Option<Step> {
    match cause {
        Cause::Exited { execution: exited } if exited == execution => Some(Step::Finish),
        Cause::TurnEnded { .. } | Cause::Exited { .. } | Cause::Started => None,
    }
}

/// Whether a file of a session, each of which is now as long as `sizes`
/// says, holds bytes past where a reading ended, which `read` gives. A
/// file shorter than its reading, which its tool wrote anew, counts too.
pub(crate) fn unread(sizes: &BTreeMap<PathBuf, u64>, read: &BTreeMap<PathBuf, u64>) -> bool {
    (sizes.iter()).any(|(file, size)| read.get(file).is_none_or(|read| read != size))
}

#[cfg(test)]
mod tests;
