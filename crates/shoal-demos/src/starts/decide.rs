use std::time::Duration;

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, last_lines};

use super::records::{Start, State};
use crate::records::Recorded;
use crate::time::UnixTime;

/// A hang guard for a demo that never ends or a worker that never places it.
pub(crate) const LIMIT: Duration = Duration::from_secs(120);

/// A request sent again after a restart answers from the kept start, and a
/// wrapper placed late is refused.
pub(crate) const KEPT: Duration = Duration::from_secs(60 * 60);

const SHOWN_LINES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Place,
    Announce,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Replacement {
    Done,
    Stop(ExecutionId),
    Wait { until: UnixTime },
    Fail,
}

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

/// A demo that took the name since the request replaced the earlier one
/// sends the request back to replace it and reserve anew, since that demo
/// may hold what the request reserved.
pub(crate) fn begin(running: bool) -> Option<(State, Effect)> {
    (!running).then_some((State::Placing, Effect::Place))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Move {
    To(State, Option<Effect>),
    TimedOut(Option<Box<Launch>>),
}

/// A start whose demo is recorded ends with that demo, so a demo never runs
/// once its start failed.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Check {
    Move(Move),
    Forget,
    Wait { until: Option<UnixTime> },
}

/// What the driver does with `start` now, or when it checks the start again
/// with no change to the start or its demo.
pub(crate) fn check(start: &Start, demos: &[Recorded], now: UnixTime) -> Check {
    if start.state != State::Placing {
        let kept_until = start.changed_at + KEPT;
        return if now >= kept_until {
            Check::Forget
        } else {
            Check::Wait {
                until: Some(kept_until),
            }
        };
    }
    if let Some(step) = advance(start, demos, now) {
        return Check::Move(step);
    }
    let recorded = demos.iter().any(|demo| demo.launch.id == start.launch);
    Check::Wait {
        until: (!recorded).then(|| start.changed_at + LIMIT),
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Reach {
    pub workspace: Option<SpaceId>,
    pub name: Option<String>,
}

/// An unrecorded demo would otherwise run after the stop. A recorded demo's
/// start ends with the demo, which the stop asks to stop.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    StillStopping,
    Superseded,
    NotStarted,
    Stopped,
}

impl Failure {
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
