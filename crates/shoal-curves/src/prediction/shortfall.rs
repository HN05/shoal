//! How far a running run used more than it was predicted to need, which
//! its key's later predictions take as their margin.
use std::time::Duration;

use crate::curve::Step;

/// The fewest runs of a key with a known shortfall before its predictions
/// add the largest of them as their margin, rather than its estimate's.
pub(super) const ENOUGH_SHORTFALLS: usize = 10;

/// The largest of `shortfalls`, none while they are fewer than
/// [`ENOUGH_SHORTFALLS`].
pub(super) fn most_of(shortfalls: impl IntoIterator<Item = u64>) -> Option<u64> {
    let shortfalls: Vec<u64> = shortfalls.into_iter().collect();
    match shortfalls.len() >= ENOUGH_SHORTFALLS {
        true => shortfalls.into_iter().max(),
        false => None,
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Shortfall {
    /// The least cost per unit predicted so far, none before the first
    /// prediction.
    least_per_unit: Option<u64>,
    /// How long after the run's start the complete steps compared so far
    /// end. A doubled step matches the run from its start again, and the
    /// least prediction may have fallen since its earlier part was
    /// compared.
    compared_until: Duration,
    /// The most bytes a compared step used past the least prediction
    /// before it.
    most: u64,
}

impl Shortfall {
    /// Compare the complete `step` that starts `start` after the run's and
    /// lasts `length` with the least the run was predicted to need before
    /// it, unless every part of it was compared before.
    pub(super) fn compare(&mut self, (start, length): (Duration, Duration), step: &Step) {
        self.compare_filling((start, length), step);
        self.compared_until = self.compared_until.max(start + length);
    }

    /// Compare a `step` that may still be filling, as [`Self::compare`]
    /// does, and again once it completes. A run's last step never
    /// completes.
    pub(super) fn compare_filling(&mut self, (start, length): (Duration, Duration), step: &Step) {
        let Some(least) = self.least_per_unit else {
            return;
        };
        if start + length <= self.compared_until {
            return;
        }
        let units = u64::from(step.concurrency.unwrap_or(1).max(1));
        let predicted = least.saturating_mul(units);
        self.most = self.most.max(step.memory.saturating_sub(predicted));
    }

    pub(super) fn predicted(&mut self, per_unit: u64) {
        let least = (self.least_per_unit).map_or(per_unit, |least| least.min(per_unit));
        self.least_per_unit = Some(least);
    }

    pub(super) fn most(&self) -> Option<u64> {
        self.least_per_unit.map(|_| self.most)
    }
}
