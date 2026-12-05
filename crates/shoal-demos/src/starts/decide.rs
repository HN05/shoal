//! The decisions of a demo start: what a request does about the running
//! demo of its name, whether it records its start, and how the driver moves
//! a start on from what it read, with the effect each move starts once it
//! commits.
use std::time::Duration;

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, last_lines};

use super::records::{Start, State};
use crate::records::Recorded;
use crate::time::UnixTime;

/// How long a request waits for the demo it replaces to end, and a start
/// for its wrapper to record its demo: a hang guard for a demo that never
/// ends or a worker that never places it.
pub(crate) const LIMIT: Duration = Duration::from_secs(120);

/// How long a start that ran or failed stays: a request sent again after a
/// restart answers it, and a wrapper its worker places late is refused.
pub(crate) const KEPT: Duration = Duration::from_secs(60 * 60);

/// How many of a failed demo's last lines its error shows.
const SHOWN_LINES: usize = 20;

/// What a move starts once it commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Start the worker that places the start's demo.
    Place,
    /// Tell the space above that the demo runs.
    Announce,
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

/// What a request does about `running`, the running demo of its name,
/// having asked `asked` to stop at the time it gives.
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

/// Whether a request records its start, given whether a demo of its name
/// runs: one that took the name since the request replaced the earlier one
/// sends the request back to replace it and reserve anew, since that demo
/// may hold what the request reserved.
pub(crate) fn begin(running: bool) -> Option<(State, Effect)> {
    (!running).then_some((State::Placing, Effect::Place))
}

/// How the driver moves a start on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Move {
    /// Into this state, starting this effect.
    To(State, Option<Effect>),
    /// Its wrapper did not record its demo in time; it fails with what the
    /// place its worker reported, if any, shows.
    TimedOut(Option<Box<Launch>>),
}

/// How the driver moves `start` on at `now`, given the demos recorded in its
/// workspace; none while it waits. A start whose demo is recorded ends with
/// that demo: it runs, or its execution ends first and fails the start, so
/// a demo never runs once its start failed.
pub(crate) fn advance(start: &Start, demos: &[Recorded], now: UnixTime) -> Option<Move> {
    if start.state != State::Placing {
        return None;
    }
    match demos.iter().find(|demo| demo.launch.id == start.launch) {
        Some(own) if own.has_run => Some(Move::To(State::Running, Some(Effect::Announce))),
        Some(_) => None,
        None if now >= start.changed_at + LIMIT => {
            let launch = (start.place.clone()).map(|place| start.placed.demo.clone().placed(place));
            Some(Move::TimedOut(launch.map(Box::new)))
        }
        None => None,
    }
}

/// When the driver must look at `start` again though nothing changed: at
/// its limit while its wrapper has not recorded its demo among `demos`.
pub(crate) fn deadline(start: &Start, demos: &[Recorded]) -> Option<UnixTime> {
    let recorded = demos.iter().any(|demo| demo.launch.id == start.launch);
    (start.state == State::Placing && !recorded).then(|| start.changed_at + LIMIT)
}

/// What a stop reaches: the demo `name`, or every demo, of `workspace`, or
/// of every workspace.
#[derive(Debug, Clone, Default)]
pub(crate) struct Reach {
    pub workspace: Option<SpaceId>,
    pub name: Option<String>,
}

/// Whether a stop that reaches `reach` fails `start`: one that claims its
/// demo's name while its wrapper has not recorded the demo among `demos`,
/// which would otherwise run after the stop. A recorded demo's start ends
/// with the demo, which the stop asks to stop.
pub(crate) fn stops_start(start: &Start, demos: &[Recorded], reach: &Reach) -> bool {
    let reached = reach
        .workspace
        .as_ref()
        .is_none_or(|id| start.workspace == *id)
        && reach.name.as_ref().is_none_or(|name| start.name == *name);
    reached
        && start.state == State::Placing
        && !demos.iter().any(|demo| demo.launch.id == start.launch)
}

/// Why a start failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The demo it replaces did not end in time.
    StillStopping,
    /// Another start of its name took its place.
    Superseded,
    /// Its wrapper ended before its command ran, or did not record its demo
    /// in time.
    NotStarted,
    /// A stop reached it before its wrapper recorded its demo.
    Stopped,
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
            Self::Stopped => format!("demo {name} was stopped before it ran"),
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
