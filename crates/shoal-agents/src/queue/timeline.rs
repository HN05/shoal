use std::time::Duration;

use shoal_protocol::time::UnixTime;

use super::state::{PauseState, RunningMeasured};
use crate::capacity::{self, Activity};

#[derive(Debug, Clone, Default)]
pub struct Timeline {
    pub now: UnixTime,
    pub running: Vec<Running>,
    /// The memory free now counts this as RAM left.
    pub swap: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Running {
    pub holds: u64,
    pub margin: u64,
    pub end: End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    In(Duration),
    Overran(Duration),
    Unknown,
}

impl End {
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
    pub fn of((holds, margin): (u64, u64), active: Duration, runs_for: Option<Duration>) -> Self {
        Self {
            holds,
            margin,
            end: End::of(runs_for, active),
        }
    }

    pub fn ends_in(&self) -> Option<Duration> {
        match self.end {
            End::In(ends_in) => Some(ends_in),
            End::Overran(_) | End::Unknown => None,
        }
    }

    /// Once it ran past its prediction, as long again as it has overrun.
    fn booked_end(&self) -> Option<Duration> {
        match self.end {
            End::In(ends_in) | End::Overran(ends_in) => Some(ends_in),
            End::Unknown => None,
        }
    }

    /// `None` while it is paused, as it then waits to resume as waiting work
    /// does.
    pub fn command(run: &RunningMeasured) -> Option<Self> {
        let outlasting = run.swapped.saturating_add(run.cached);
        let margin = capacity::unused_margin(run.expected, run.margin, run.using);
        let holds = (frees(run.expected, run.using, outlasting), margin);
        (run.pause == PauseState::Running).then(|| Self::of(holds, run.active, run.runs_for))
    }

    /// What a job that nothing reads in its scopes holds may be out of RAM, or
    /// cache that outlasts it, so it frees only what it has yet to use.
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

fn frees(expected: u64, using: u64, outlasting: u64) -> u64 {
    expected.max(using).saturating_sub(outlasting)
}

pub fn remaining(runs_for: Option<Duration>, active: Duration) -> Option<Duration> {
    runs_for.and_then(|runs_for| runs_for.checked_sub(active))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booking {
    At { after: Duration, spare: u64 },
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    EndsFirst,
    Beside(u64),
}

impl Timeline {
    /// Once no build runs, the first starts whatever it needs, so it starts by
    /// the last predicted end.
    pub fn booking(&self, needed: u64, free: i128) -> Booking {
        self.booking_beside(needed, free, &[])
    }

    /// Nothing predicts the ends of the builds the pass started already.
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

    fn covered(&self, pool: u64) -> i128 {
        i128::from(pool.min(self.swap))
    }

    pub fn at(&self, after: Duration) -> UnixTime {
        self.now + after
    }
}

impl Booking {
    pub fn now(free: i128) -> Self {
        Self::At {
            after: Duration::ZERO,
            spare: u64::try_from(free - 1).unwrap_or(0),
        }
    }

    pub fn passes(&self, memory: u64, runs_for: Option<Duration>) -> Option<Pass> {
        let Booking::At { after, spare } = *self else {
            return None;
        };
        if runs_for.is_some_and(|runs_for| runs_for <= after) {
            return Some(Pass::EndsFirst);
        }
        (memory <= spare).then_some(Pass::Beside(memory))
    }

    pub fn outlasted_by(&mut self, memory: u64, runs_for: Option<Duration>) {
        if let Booking::At { after, spare } = self
            && !runs_for.is_some_and(|runs_for| runs_for <= *after)
        {
            *spare = spare.saturating_sub(memory);
        }
    }

    pub fn passed(&mut self, pass: Pass) {
        if let (Booking::At { spare, .. }, Pass::Beside(memory)) = (self, pass) {
            *spare = spare.saturating_sub(memory);
        }
    }
}

#[cfg(test)]
mod tests;
