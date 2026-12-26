//! What a run is expected to hold and use in each step ahead.
use std::time::Duration;

use crate::profile::{PROFILE_STEPS, Profile};

/// The memory, in bytes, and the CPU, in thousandths of a core, that a run
/// uses in each step from now for as long as it runs. Both are the run's
/// whole use then, what it holds now included, never what it adds to it.
///
/// Every later time has a value: past the steps told apart, a run that
/// still runs uses [`Profile::at`]'s last. When it ends is
/// [`End`](super::End)'s to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demand {
    pub memory: Band,
    /// None where no run the forecast reads had its CPU measured.
    pub millicores: Option<Band>,
}

/// An amount in each step from now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Band {
    /// The median of what the run may use in the step.
    pub likely: Profile,
    /// What the run stays within in the step with a chance of
    /// [`HIGH`](super::HIGH), wherever in time its phases may fall.
    pub high: Profile,
}

/// When something a run is expected to do may come, from now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub earliest: Duration,
    /// It has come and gone by then; none where the evidence ends before
    /// saying so, so that it may still come at any later time.
    pub latest: Option<Duration>,
}

/// How much of a step's work a run does in a step, against the earlier runs
/// its forecast reads: below 1 where it gets less CPU than it could use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace(f64);

impl Pace {
    pub const FULL: Self = Self(1.0);

    /// A pace of `done` work in the time `wanted` work takes, none where
    /// either is nothing: work that stands still has no end to stretch to.
    pub fn of(done: Duration, wanted: Duration) -> Option<Self> {
        let pace = done.as_secs_f64() / wanted.as_secs_f64();
        (pace.is_finite() && pace > 0.0).then_some(Self(pace))
    }

    /// How long work takes at this pace that takes `time` at full pace.
    pub fn stretches(self, time: Duration) -> Duration {
        Duration::try_from_secs_f64(time.as_secs_f64() / self.0).unwrap_or(Duration::MAX)
    }
}

impl Demand {
    /// The demand of a run that goes on at `pace`: each step ahead comes
    /// that much later or sooner. CPU keeps its amount, since the pace says
    /// how much of it the run gets.
    pub fn stretched(&self, pace: Pace) -> Self {
        let stretch = |band: &Band| band.map(|profile| stretched(profile, pace));
        Self {
            memory: stretch(&self.memory),
            millicores: self.millicores.as_ref().map(stretch),
        }
    }

    /// The demand of a run that waits `by` first, holding `memory` and
    /// using no CPU.
    pub fn deferred(&self, by: Duration, memory: u64) -> Self {
        let defer = |band: &Band, holding: u64| band.map(|profile| profile.deferred(by, holding));
        Self {
            memory: defer(&self.memory, memory),
            millicores: self.millicores.as_ref().map(|band| defer(band, 0)),
        }
    }
}

impl Band {
    fn map(&self, change: impl Fn(&Profile) -> Profile) -> Self {
        Self {
            likely: change(&self.likely),
            high: change(&self.high),
        }
    }
}

/// `profile` with each step ahead holding the most of the steps that the
/// run reaches in it at `pace`.
fn stretched(profile: &Profile, pace: Pace) -> Profile {
    let length = profile.len();
    let reached = |step: usize| step as f64 * pace.0;
    // A step it reaches only part of counts whole.
    let most = |from: f64, end: f64| {
        let from = (from as usize).min(length);
        let end = (end.ceil() as usize).clamp(from + 1, length + 1);
        (from..end).map(|step| profile.at(step)).max().unwrap_or(0)
    };
    let steps = ((length as f64 / pace.0).ceil() as usize).min(PROFILE_STEPS);
    let ahead = (0..steps).map(|step| most(reached(step), reached(step + 1)));
    Profile::new(ahead.collect(), most(reached(steps), f64::INFINITY))
}
