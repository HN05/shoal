//! The transitions of a demo start: the state it begins in, and how the
//! driver moves it on from what it read, with the effect each transition
//! starts once it commits.
use std::time::Duration;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::demos::{Launch, last_lines};

use super::records::{Start, State};
use crate::records::Recorded;
use crate::time::UnixTime;

/// How long a start waits for the demo it replaces to end, and for its own
/// to run once placing: a hang guard for a demo that never ends or a worker
/// that never records it.
pub(crate) const LIMIT: Duration = Duration::from_secs(120);

/// How long a start that ran or failed stays: a request sent again after a
/// restart answers it, and a wrapper its worker places late is refused.
pub(crate) const KEPT: Duration = Duration::from_secs(60 * 60);

/// How many of a failed demo's last lines its error shows.
const SHOWN_LINES: usize = 20;

/// What a transition starts once it commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Ask the demo this execution runs to stop.
    Stop(ExecutionId),
    /// Start the worker that places the start's demo.
    Place,
    /// Tell the space above that the demo runs.
    Announce,
}

/// Where a start begins, given the execution of the running demo of its
/// name, if any.
pub(crate) fn begin(running: Option<ExecutionId>) -> (State, Effect) {
    match running {
        Some(execution) => (State::Replacing(execution.clone()), Effect::Stop(execution)),
        None => (State::Placing, Effect::Place),
    }
}

/// What a request does about the running demo of its name before it
/// reserves what its preset needs, which that demo holds until it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Replacement {
    /// No other demo has the name.
    Done,
    /// Ask the demo this execution runs to stop.
    Stop(ExecutionId),
    /// Wait for the demo it asked to stop to end, until then.
    Wait { until: UnixTime },
    /// That demo did not end in time.
    Fail,
}

/// What a request that began at `began` does about `running`, the running
/// demo of its name, having asked `asked` to stop at `asked_at`.
pub(crate) fn replacement(
    running: Option<&ExecutionId>,
    asked: Option<(&ExecutionId, UnixTime)>,
    now: UnixTime,
) -> Replacement {
    let Some(running) = running else {
        return Replacement::Done;
    };
    match asked {
        Some((asked, asked_at)) if asked == running => {
            let until = asked_at + LIMIT;
            if now < until {
                Replacement::Wait { until }
            } else {
                Replacement::Fail
            }
        }
        Some(_) | None => Replacement::Stop(running.clone()),
    }
}

/// How the driver moves a start on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Move {
    /// Into this state, starting this effect.
    To(State, Option<Effect>),
    /// Its demo did not run in time; it fails with what the place of its
    /// recorded launch, if any, shows.
    TimedOut(Option<Box<Launch>>),
}

/// How the driver moves `start` on at `now`, given the demos recorded in its
/// workspace; none while it waits.
pub(crate) fn advance(start: &Start, demos: &[Recorded], now: UnixTime) -> Option<Move> {
    let expired = now >= start.changed_at + LIMIT;
    match &start.state {
        State::Replacing(execution) => {
            if !demos.iter().any(|demo| demo.execution_id == *execution) {
                Some(Move::To(State::Placing, Some(Effect::Place)))
            } else if expired {
                let error = Failure::StillStopping.message(&start.name, "");
                Some(Move::To(State::Failed(error), None))
            } else {
                None
            }
        }
        State::Placing => {
            let own = demos.iter().find(|demo| demo.launch.id == start.launch);
            if own.is_some_and(|demo| demo.has_run) {
                Some(Move::To(State::Running, Some(Effect::Announce)))
            } else if expired {
                Some(Move::TimedOut(
                    own.map(|demo| Box::new(demo.launch.clone())),
                ))
            } else {
                None
            }
        }
        State::Running | State::Failed(_) => None,
    }
}

/// When the driver must look at `start` again though nothing changed.
pub(crate) fn deadline(start: &Start) -> Option<UnixTime> {
    match start.state {
        State::Replacing(_) | State::Placing => Some(start.changed_at + LIMIT),
        State::Running | State::Failed(_) => None,
    }
}

/// Why a start failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The demo it replaces did not end in time.
    StillStopping,
    /// Another start of its name took its place.
    Superseded,
    /// Its wrapper ended before its command ran, or it did not run in time.
    NotStarted,
}

impl Failure {
    /// The error of the start of the demo `name`, whose place shows
    /// `screen`.
    pub(crate) fn message(self, name: &str, screen: &str) -> String {
        match self {
            Self::StillStopping => format!(
                "demo {name} is still stopping; start it again once `shoal demo ls` no longer lists it"
            ),
            Self::Superseded => format!("another start of demo {name} took its place"),
            Self::NotStarted => format!(
                "demo {name} did not start{}",
                last_lines(screen, SHOWN_LINES)
                    .map(|lines| format!(":\n{lines}"))
                    .unwrap_or_default()
            ),
        }
    }
}

#[cfg(test)]
mod tests;
