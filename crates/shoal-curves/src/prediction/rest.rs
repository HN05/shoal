//! What one unit of a running run's concurrency is predicted to cost in
//! each step from now, until the earlier runs it matches end.
use super::median;
use crate::profile::Profile;

/// The median, in each step from now, of the neighbours' widened costs
/// per unit, among those that have not ended by then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rest {
    /// Each step's cost per unit, until the last neighbour ends or the
    /// steps a profile holds run out.
    ahead: Vec<u64>,
    /// The most a step past those costs per unit, none where every
    /// neighbour ends within them.
    beyond: Option<u64>,
}

impl Rest {
    /// The rest of neighbours whose costs per unit from now are `ahead`,
    /// none of it above `most`: the highest median of their own steps,
    /// which a step of time that two of their steps share may pass.
    pub(super) fn of_neighbours(ahead: Vec<Profile>, most: u64) -> Self {
        let longest = ahead.iter().map(Profile::len).max().unwrap_or(0);
        let alive = |profile: &&Profile, step: usize| step < profile.len() || profile.at(step) > 0;
        let steps = (0..longest).map(|step| {
            let costs = (ahead.iter()).filter(|profile| alive(profile, step));
            median(costs.map(|profile| profile.at(step))).map_or(0, |cost| cost.min(most))
        });
        let beyond = (ahead.iter()).map(|profile| profile.at(longest)).max();
        Self {
            ahead: steps.collect(),
            beyond: beyond.filter(|cost| *cost > 0).map(|cost| cost.min(most)),
        }
    }

    /// The bytes the run is predicted to hold in each step from now,
    /// running `units` at once, with `margin` bytes for how far its key's
    /// predictions miss, and nothing once its neighbours end.
    pub fn memory(&self, units: u32, margin: u64) -> Profile {
        let bytes = |per_unit: u64| {
            (per_unit.saturating_mul(u64::from(units.max(1)))).saturating_add(margin)
        };
        let ahead = self.ahead.iter().map(|per_unit| bytes(*per_unit));
        Profile::new(ahead.collect(), self.beyond.map_or(0, bytes))
    }
}
