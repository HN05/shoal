//! How far a running run used more than it was predicted to need, which
//! its key's later predictions take as their margin.
use std::time::Duration;

use crate::curve::Step;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Shortfall {
    /// The least cost per unit predicted so far, none before the first
    /// prediction.
    least_per_unit: Option<u64>,
    /// How long after the run's start the steps compared so far end. A
    /// doubled step matches the run from its start again, and its steps
    /// that began before then were compared before they merged.
    compared_until: Duration,
    /// The most bytes a compared step used past the least prediction
    /// before it.
    most: u64,
}

impl Shortfall {
    /// Compare the `step` that starts `start` after the run's and lasts
    /// `length` with the least the run was predicted to need before it.
    pub(super) fn compare(&mut self, start: Duration, length: Duration, step: &Step) {
        if start < self.compared_until {
            return;
        }
        self.compared_until = start + length;
        let Some(least) = self.least_per_unit else {
            return;
        };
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
