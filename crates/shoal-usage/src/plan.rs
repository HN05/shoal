//! Which sessions of a space a reading takes, and what it completes of
//! each, as `docs/design/usage.md` describes.
use std::{collections::BTreeMap, path::PathBuf};

use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::{agent::Agent, transcripts::ReportedSession};
use shoal_time::UnixTime;

use crate::positions::Recorded;

/// What asks for a reading of a space's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The turn of the agent `execution` runs ended at `ended`; without an
    /// execution, the turn of the space's current agent.
    TurnEnded {
        execution: Option<ExecutionId>,
        ended: UnixTime,
    },
    /// The agent `execution` ran ended, which ran the session `ran` names
    /// where its end read one.
    Exited {
        execution: ExecutionId,
        ran: Option<Ran>,
    },
    /// The daemon started, and reads what an earlier one left unread.
    Started,
}

/// The session an agent ran, as its end read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    pub agent: Agent,
    pub session: AgentSessionId,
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
        Cause::Exited { execution, .. } => ran(execution).then_some(Step::Finish),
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

/// The session the agent that ended ran, as `cause` names it, where
/// `listed`, the sessions the space reports, no longer holds it: an agent
/// whose space is done forgets its session as it ends.
pub(crate) fn unlisted_exit(cause: &Cause, listed: &[ReportedSession]) -> Option<ReportedSession> {
    let Cause::Exited {
        execution,
        ran: Some(ran),
    } = cause
    else {
        return None;
    };
    let listed = (listed.iter()).any(|reported| reported.session == ran.session);
    (!listed).then(|| ReportedSession {
        agent: ran.agent.clone(),
        session: ran.session.clone(),
        execution: Some(execution.clone()),
        current: false,
        continued_from: None,
    })
}

/// What a reading `cause` asks for does with a session it keeps in memory
/// that the space no longer reports, which the agent `execution` ran: an
/// agent whose space is done forgets its session as it ends.
pub(crate) fn unreported_step(cause: &Cause, execution: &ExecutionId) -> Option<Step> {
    match cause {
        Cause::Exited {
            execution: exited, ..
        } if exited == execution => Some(Step::Finish),
        Cause::TurnEnded { .. } | Cause::Exited { .. } | Cause::Started => None,
    }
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
