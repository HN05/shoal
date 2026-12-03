//! The decisions of a restart: pure functions of where it stands, its
//! record and an event, which return its next state, its record's change
//! and what follows the commit.
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;

use super::record::RestartRecord;
use super::steps::RestartState;
use crate::follow_ups::FollowUps;

/// What happens to a restart: a step's result, or a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<'a> {
    /// The daemon begins it, and stops the agent for it next.
    Begin,
    /// The stop it began did not reach the agent: the restart under way
    /// settled how the agent starts first, or the agent's wrapper
    /// reattached still running it.
    Undelivered,
    /// The agent's restore applied its options.
    Applied,
    /// The agent it is for runs as this execution now, whose wrapper's
    /// registration applied the options of the restart begun for it.
    Followed(&'a ExecutionId),
    /// Drop what the daemon keeps for later.
    Cancel,
    /// It ended, or a newer request replaced it.
    Ended,
}

/// What a decision changes, and what follows its commit.
#[must_use]
#[derive(Debug, PartialEq)]
pub struct Decision {
    pub next: Next,
    /// The record, when the decision changed it.
    pub record: Option<RestartRecord>,
    pub follow_ups: FollowUps,
}

/// Where the restart goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    Move(RestartState),
    /// It is over.
    Finish,
}

impl Decision {
    fn stay() -> Self {
        Self::next(Next::Stay)
    }

    fn next(next: Next) -> Self {
        Self {
            next,
            record: None,
            follow_ups: FollowUps::default(),
        }
    }
}

/// How `event` changes the restart that stands at `state` and carries
/// `record`. A begun restart goes on until its agent's restore applies it,
/// so only that, a newer agent's registration or its end finishes it.
pub fn decide(state: RestartState, record: &RestartRecord, event: &Event<'_>) -> Decision {
    use RestartState::{Begun, Waiting};
    match (state, event) {
        (Waiting, Event::Begin) => Decision::next(Next::Move(Begun)),
        // It waits for the daemon to act on it again.
        (Begun, Event::Undelivered) => Decision {
            follow_ups: FollowUps::wake(Wake::Agents),
            ..Decision::next(Next::Move(Waiting))
        },
        (Begun, Event::Applied | Event::Followed(_)) | (Waiting, Event::Cancel) => {
            Decision::next(Next::Finish)
        }
        // One kept for later follows its agent to the execution it runs as
        // now.
        (Waiting, Event::Followed(to)) => Decision {
            record: Some(record.following(to)),
            ..Decision::stay()
        },
        (_, Event::Ended) => Decision::next(Next::Finish),
        (Begun, Event::Begin | Event::Cancel) | (Waiting, Event::Undelivered | Event::Applied) => {
            Decision::stay()
        }
    }
}

#[cfg(test)]
mod tests;
