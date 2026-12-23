//! Memory over time, as admission plans it: when each running build is
//! predicted to end and what its end frees, the booking of the
//! highest-ranked build that waits for memory, and whether a build ranked
//! below it may start before it. `docs/design/queue.md` gives the rules.
use std::time::Duration;

use shoal_protocol::time::UnixTime;

use super::state::{PauseState, RunningMeasured};
use crate::capacity::{self, Activity};

/// The running jobs, commands and seed builds as one admission pass reads
/// them.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    /// The time of the pass, from which bookings count.
    pub now: UnixTime,
    pub running: Vec<Running>,
    /// The free swap on disk that holds the running builds' margins, which
    /// the memory free now counts as RAM left; none where the reserve stays
    /// in RAM.
    pub swap: u64,
}

/// A running job, command or seed build as the timeline counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    /// What it holds in RAM and has yet to use, which its end frees.
    pub holds: u64,
    /// What it has yet to use of what its estimate adds for how far its
    /// predictions miss, which joins the running builds' pooled reserve,
    /// and which swap on disk may hold until it ends.
    pub margin: u64,
    pub end: End,
}

/// When a running build is predicted to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// After this long, its margin included.
    In(Duration),
    /// It has run this long past its predicted end.
    Overran(Duration),
    /// How long it takes is unknown.
    Unknown,
}

impl End {
    /// The end of a run predicted to take `runs_for`, none while that is
    /// unknown, after running `active` of its own time.
    pub fn of(runs_for: Option<Duration>, active: Duration) -> Self {
        let Some(runs_for) = runs_for else {
            return Self::Unknown;
        };
        match runs_for.checked_sub(active) {
            Some(left) => Self::In(left),
            None => Self::Overran(active - runs_for),
        }
    }
}

impl Running {
    /// A run that has run for `active`, of its own time, and is predicted
    /// to take `runs_for`, holding `holds`, `margin` of it for how far its
    /// predictions miss.
    pub fn of((holds, margin): (u64, u64), active: Duration, runs_for: Option<Duration>) -> Self {
        Self {
            holds,
            margin,
            end: End::of(runs_for, active),
        }
    }

    /// How long until it is predicted to end, its margin included; none
    /// while how long it takes is unknown, and once it ran past that.
    pub fn ends_in(&self) -> Option<Duration> {
        match self.end {
            End::In(ends_in) => Some(ends_in),
            End::Overran(_) | End::Unknown => None,
        }
    }

    /// How long until a booking predicts it to end: at its predicted end,
    /// or once it ran past that, after as long again as it has overrun, so
    /// the longer it overruns, the later its booked end.
    fn booked_end(&self) -> Option<Duration> {
        match self.end {
            End::In(ends_in) | End::Overran(ends_in) => Some(ends_in),
            End::Unknown => None,
        }
    }

    /// The admitted command or seed build `run`, none while it is paused:
    /// it then waits to resume as waiting work does.
    pub fn command(run: &RunningMeasured) -> Option<Self> {
        let outlasting = run.swapped.saturating_add(run.cached);
        let margin = capacity::unused_margin(run.expected, run.margin, run.using);
        let holds = (frees(run.expected, run.using, outlasting), margin);
        (run.pause == PauseState::Running).then(|| Self::of(holds, run.active, run.runs_for))
    }

    /// The running CI job of `activity`, none for other work, where a job
    /// without an estimate counts at `unestimated`. A job that
    /// nothing reads in its scopes frees only what it has yet to use: what
    /// it holds may be out of RAM, or cache that outlasts it.
    pub fn job(activity: &Activity, unestimated: u64) -> Option<Self> {
        let Activity::Job {
            age,
            cost,
            memory,
            outlasting,
        } = *activity
        else {
            return None;
        };
        let expected = cost.memory().unwrap_or(unestimated);
        let using = memory.unwrap_or(0);
        let holds = frees(expected, using, outlasting.unwrap_or(using));
        let runs_for = cost.estimate.and_then(|estimate| estimate.runs_for());
        let margin =
            (cost.estimate.and_then(|estimate| estimate.margin)).map_or(0, |margin| margin.memory);
        let margin = capacity::unused_margin(expected, margin, using);
        Some(Self::of((holds, margin), age, runs_for))
    }
}

/// What the end of a run expected to use `expected` bytes frees of RAM,
/// where it holds `using` now, `outlasting` of which its end frees no RAM
/// of: what it holds in RAM and has yet to use, but for that.
fn frees(expected: u64, using: u64, outlasting: u64) -> u64 {
    expected.max(using).saturating_sub(outlasting)
}

/// What a run predicted to take `runs_for` has left of that after running
/// `active` of its own time: none while how long it takes is unknown, and
/// once it ran past that.
pub fn remaining(runs_for: Option<Duration>, active: Duration) -> Option<Duration> {
    runs_for.and_then(|runs_for| runs_for.checked_sub(active))
}

/// When the highest-ranked build that waits for memory starts, as the
/// running builds' predicted ends say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booking {
    /// Once `after` has passed, with `spare` bytes left beside it then.
    At { after: Duration, spare: u64 },
    /// Not before a running build of unknown length ends.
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
    /// holds, its margin only what it releases of the running builds'
    /// pooled reserve, less what swap on disk held of that. Once no build
    /// runs, the first starts whatever it needs, so it starts by the last
    /// predicted end. Nothing running predicts nothing. Builds that end
    /// together free their memory together. The memory left beside it
    /// keeps it more than it needs, as its start does.
    pub fn booking(&self, needed: u64, free: i128) -> Booking {
        self.booking_beside(needed, free, &[])
    }

    /// [`Self::booking`] beside the builds the pass started already, whose
    /// margins pool with the running builds' and whose ends nothing
    /// predicts yet, so each running build's end releases less of the
    /// pool.
    pub fn booking_beside(&self, needed: u64, free: i128, started: &[u64]) -> Booking {
        let mut ends: Vec<&Running> = (self.running.iter())
            .filter(|run| run.booked_end().is_some())
            .collect();
        ends.sort_unstable_by_key(|run| run.booked_end());
        let margins = self.running.iter().map(|run| run.margin);
        let mut squares = capacity::PooledMargins::of(margins.chain(started.iter().copied()));
        let mut free = free;
        for ending in ends.chunk_by(|one, other| one.booked_end() == other.booked_end()) {
            let before = squares.pool();
            squares.remove(ending.iter().map(|run| run.margin));
            let after = squares.pool();
            // Their margins free only what they release of the pool.
            let frees = (ending.iter()).fold(0, |sum, run| {
                sum + i128::from(run.holds.saturating_sub(run.margin))
            });
            let released = i128::from(before - after);
            free += frees + released - (self.covered(before) - self.covered(after));
            if free > i128::from(needed) {
                let spare = free - i128::from(needed) - 1;
                return Booking::At {
                    after: ending[0].booked_end().unwrap_or_default(),
                    spare: u64::try_from(spare).unwrap_or(u64::MAX),
                };
            }
        }
        match ends.last().and_then(|run| run.booked_end()) {
            Some(after) if ends.len() == self.running.len() => Booking::At { after, spare: 0 },
            _ => Booking::Unknown,
        }
    }

    /// What swap on disk holds of running builds' margins pooled into
    /// `pool`.
    fn covered(&self, pool: u64) -> i128 {
        i128::from(pool.min(self.swap))
    }

    /// When `after` has passed since the pass.
    pub fn at(&self, after: Duration) -> UnixTime {
        self.now + after
    }
}

impl Booking {
    /// A start that waits for nothing the running builds' ends decide,
    /// with `free` bytes left beside it once it starts. As a booking does,
    /// it keeps the booked build more than it needs.
    pub fn now(free: i128) -> Self {
        Self::At {
            after: Duration::ZERO,
            spare: u64::try_from(free - 1).unwrap_or(0),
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

    /// Leave less beside the booked build once a build that runs past it
    /// took `memory` more than the booking counted, unless it is predicted
    /// to end first, in `runs_for`.
    pub fn outlasted_by(&mut self, memory: u64, runs_for: Option<Duration>) {
        if let Booking::At { after, spare } = self
            && !runs_for.is_some_and(|runs_for| runs_for <= *after)
        {
            *spare = spare.saturating_sub(memory);
        }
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
