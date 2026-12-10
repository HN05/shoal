//! Memory over time, as admission plans it: when each running build is
//! predicted to end and what its end frees, the booking of the
//! highest-ranked build that waits for memory, and whether a build ranked
//! below it may start before it. `docs/design/queue.md` gives the rules.
use std::time::Duration;

use shoal_protocol::time::UnixTime;

use super::state::{PauseState, RunningMeasured};
use crate::capacity::Activity;

/// The running jobs, commands and seed builds as one admission pass reads
/// them.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    /// The time of the pass, from which bookings count.
    pub now: UnixTime,
    pub running: Vec<Running>,
}

/// A running job, command or seed build as the timeline counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    /// What it holds and has yet to use, which its end frees.
    pub holds: u64,
    /// How long until it is predicted to end, its margin included; none
    /// while how long it takes is unknown, and once it ran past that.
    pub ends_in: Option<Duration>,
}

impl Running {
    /// A run that has run for `active`, of its own time, and is predicted
    /// to take `runs_for`, holding `holds`.
    pub fn of(holds: u64, active: Duration, runs_for: Option<Duration>) -> Self {
        Self {
            holds,
            ends_in: runs_for.and_then(|runs_for| runs_for.checked_sub(active)),
        }
    }

    /// The admitted command or seed build `run`, none while it is paused:
    /// it then waits to resume as waiting work does.
    pub fn command(run: &RunningMeasured) -> Option<Self> {
        let holds = run.expected.max(run.using);
        (run.pause == PauseState::Running).then(|| Self::of(holds, run.active, run.runs_for))
    }

    /// The running CI job of `activity`, none for other work, where a job
    /// without an estimate counts at an agent's start, `agent`.
    pub fn job(activity: &Activity, agent: u64) -> Option<Self> {
        let Activity::Job { age, cost, memory } = *activity else {
            return None;
        };
        let expected = cost.memory().unwrap_or(agent);
        let holds = expected.max(memory.unwrap_or(0));
        let runs_for = cost.estimate.and_then(|estimate| estimate.runs_for());
        Some(Self::of(holds, age, runs_for))
    }
}

/// When the highest-ranked build that waits for memory starts, as the
/// running builds' predicted ends say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booking {
    /// Once `after` has passed, with `spare` bytes left beside it then.
    At { after: Duration, spare: u64 },
    /// Not before a running build whose end is unknown ends.
    Unknown,
}

/// How a build ranked below the booked one may start before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// It is predicted, with its margin, to end before the booking.
    EndsFirst,
    /// It fits in the memory left beside the booked build, which it may
    /// then hold for as long as it runs.
    Beside(u64),
}

impl Timeline {
    /// When a build that needs more than `needed` bytes starts, where
    /// `free` is left now and each running build's end frees what it
    /// holds. Once no build runs, the first starts whatever it needs, so it
    /// starts by the last predicted end. Nothing running predicts nothing.
    pub fn booking(&self, needed: u64, free: i128) -> Booking {
        let mut ends: Vec<(Duration, u64)> = (self.running.iter())
            .filter_map(|run| Some((run.ends_in?, run.holds)))
            .collect();
        ends.sort_unstable();
        let mut free = free;
        for (after, holds) in &ends {
            free += i128::from(*holds);
            if free > i128::from(needed) {
                let spare = u64::try_from(free - i128::from(needed)).unwrap_or(u64::MAX);
                return Booking::At {
                    after: *after,
                    spare,
                };
            }
        }
        match ends.last() {
            Some((after, _)) if ends.len() == self.running.len() => Booking::At {
                after: *after,
                spare: 0,
            },
            _ => Booking::Unknown,
        }
    }

    /// When `after` has passed since the pass.
    pub fn at(&self, after: Duration) -> UnixTime {
        self.now + after
    }
}

impl Booking {
    /// A start that waits for nothing the running builds' ends decide.
    pub fn now() -> Self {
        Self::At {
            after: Duration::ZERO,
            spare: 0,
        }
    }

    /// How a build ranked below the booked one, expected to use `memory`
    /// bytes and to take `runs_for`, none while that is unknown, may start
    /// before it, none where it may not.
    pub fn passes(&self, memory: u64, runs_for: Option<Duration>) -> Option<Pass> {
        let Booking::At { after, spare } = *self else {
            return None;
        };
        if runs_for.is_some_and(|runs_for| runs_for <= after) {
            return Some(Pass::EndsFirst);
        }
        (memory <= spare).then_some(Pass::Beside(memory))
    }

    /// Leave less beside the booked build once `pass` started.
    pub fn passed(&mut self, pass: Pass) {
        if let (Booking::At { spare, .. }, Pass::Beside(memory)) = (self, pass) {
            *spare = spare.saturating_sub(memory);
        }
    }
}

#[cfg(test)]
mod tests;
