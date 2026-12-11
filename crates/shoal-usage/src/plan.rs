use std::{collections::BTreeMap, path::PathBuf};

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::transcripts::ReportedSession;
use shoal_time::UnixTime;

use crate::positions::{Position, Recorded, Stage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cause {
    TurnEnded {
        execution: Option<ExecutionId>,
        ended: UnixTime,
    },
    Exited,
    Started,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// An execution that waits for its wrapper to reattach counts as
    /// recorded.
    Running,
    Ended,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Read,
    /// Its agent's turn ended at `ended`, so no report of its main agent
    /// follows the responses reported before.
    Settle {
        ended: UnixTime,
    },
    Finish,
}

/// A position tells of the session's execution alone: a session that a later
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

/// It reads a session only while it holds a response no reading recorded,
/// unless its agent's turn or its agent ended.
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

fn ran_turn(execution: Option<&ExecutionId>, session: &ReportedSession) -> bool {
    match execution {
        Some(execution) => session.execution.as_ref() == Some(execution),
        None => session.current,
    }
}

/// A space no longer reports a session whose reading did not finish, as a
/// done space's agent forgets its session as it ends.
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

/// A file shorter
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
