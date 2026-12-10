//! Which sessions of a space a reading takes, and what it completes of
//! each, as `docs/design/usage.md` describes.
use std::{collections::BTreeMap, path::PathBuf};

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::transcripts::ReportedSession;
use shoal_time::UnixTime;

use crate::positions::{Position, Recorded, Stage};

/// What asks for a reading of a space's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The turn of the agent `execution` runs ended at `ended`; without an
    /// execution, the turn of the space's current agent.
    TurnEnded {
        execution: Option<ExecutionId>,
        ended: UnixTime,
    },
    /// An agent of the space ended, whose end recorded its session's end.
    Exited,
    /// The daemon started, and reads what an earlier one left unread.
    Started,
}

/// Where a session's agent stands, as the store tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Its agent may still run: its execution is recorded, as one that
    /// waits for its wrapper to reattach is, and no end of it is.
    Running,
    /// Its agent ended, and no reading finished the session since.
    Ended,
    /// A reading finished the session after its agent ended.
    Finished,
}

/// What a reading completes of one session once it read the bytes its
/// tool appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Its agent's turn goes on: the responses still open wait.
    Read,
    /// Its agent's turn ended at `ended`, so no report of its main agent
    /// follows the responses reported before.
    Settle { ended: UnixTime },
    /// Its agent ended, so nothing follows.
    Finish,
}

/// Where the agent of `session` stands, which `position` read and whose
/// execution the store records or not, as `recorded` says. A position
/// tells of the session's execution alone: a session that a later
/// execution resumed runs again.
pub(crate) fn standing(
    session: &ReportedSession,
    position: Option<&Position>,
    recorded: bool,
) -> Standing {
    let stage = position
        .filter(|position| session.execution.as_ref() == Some(&position.execution))
        .map(|position| position.stage);
    match stage {
        Some(Stage::Finished) => Standing::Finished,
        Some(Stage::Ended) => Standing::Ended,
        Some(Stage::Reading) | None if !recorded => Standing::Ended,
        Some(Stage::Reading) | None => Standing::Running,
    }
}

/// What a reading `cause` asks for does with `session`, whose agent stands
/// as `standing` says; none where it leaves the session alone. It reads a
/// session only while it holds a response no reading recorded, which
/// `unread` tells, unless its agent's turn or its agent ended.
pub(crate) fn step(
    cause: &Cause,
    session: &ReportedSession,
    standing: Standing,
    unread: bool,
) -> Option<Step> {
    match standing {
        Standing::Ended => return Some(Step::Finish),
        Standing::Finished => return unread.then_some(Step::Finish),
        Standing::Running => {}
    }
    match cause {
        Cause::TurnEnded { execution, ended } if ran_turn(execution.as_ref(), session) => {
            Some(Step::Settle { ended: *ended })
        }
        Cause::TurnEnded { .. } | Cause::Exited | Cause::Started => unread.then_some(Step::Read),
    }
}

/// Whether `session` is the one whose turn ended in the agent `execution`
/// runs; without one, the space's current session.
fn ran_turn(execution: Option<&ExecutionId>, session: &ReportedSession) -> bool {
    match execution {
        Some(execution) => session.execution.as_ref() == Some(execution),
        None => session.current,
    }
}

/// The sessions a reading of a space takes: `listed`, those the space
/// reports, and those of `unfinished`, the positions of the space whose
/// reading did not finish, which it no longer reports, as a done space's
/// agent forgets its session as it ends.
pub(crate) fn sessions(
    listed: Vec<ReportedSession>,
    unfinished: &[Position],
) -> Vec<ReportedSession> {
    let forgotten: Vec<ReportedSession> = (unfinished.iter())
        .filter(|position| {
            !listed
                .iter()
                .any(|reported| reported.session == position.session)
        })
        .map(|position| ReportedSession {
            agent: position.agent.clone(),
            session: position.session.clone(),
            execution: Some(position.execution.clone()),
            current: false,
            continued_from: None,
        })
        .collect();
    listed.into_iter().chain(forgotten).collect()
}

/// Whether a session, each of whose files is now as long as `sizes` says,
/// holds a response no reading recorded, as `recorded` tells: in bytes past
/// where a reading ended, or one a reading left unfinished. A file shorter
/// than its reading, which its tool wrote anew, counts too.
pub(crate) fn unread(
    sizes: &BTreeMap<PathBuf, u64>,
    recorded: &BTreeMap<PathBuf, Recorded>,
) -> bool {
    (sizes.iter()).any(|(file, size)| {
        recorded
            .get(file)
            .is_none_or(|recorded| recorded.to != *size || recorded.unfinished)
    })
}

#[cfg(test)]
mod tests;
