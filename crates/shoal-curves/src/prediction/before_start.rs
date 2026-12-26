//! What a run is predicted to hold in each step of time before it starts,
//! from the whole earlier runs of its key.
use super::{MIN_EARLIER_RUNS, widened};
use crate::{curve::Curve, profile::Profile};

/// The share of the earlier runs, in hundredths, that a waiting run's
/// profile covers in each step.
const COVERED_PERCENT: usize = 95;

/// The profile of a run that has yet to start: in each step of time from
/// its start, the 95th percentile of what the `earlier` runs held then,
/// each run's memory widened in time as a neighbour's is, and a run that
/// ended by then holding nothing. None where fewer than
/// [`MIN_EARLIER_RUNS`] hold a reading.
pub fn waiting_profile<'a>(earlier: impl IntoIterator<Item = &'a Curve>) -> Option<Profile> {
    let runs: Vec<Profile> = (earlier.into_iter())
        .filter(|curve| curve.steps().iter().flatten().next().is_some())
        .map(memory_over_time)
        .collect();
    if runs.len() < MIN_EARLIER_RUNS {
        return None;
    }
    let longest = runs.iter().map(Profile::len).max().unwrap_or(0);
    let covered = |step: usize| covering(runs.iter().map(|run| run.at(step)));
    let steps = (0..longest).map(covered).collect();
    Some(Profile::new(steps, covered(longest)))
}

/// A whole run's memory widened in time, from its start, nothing in a
/// step that held no reading.
fn memory_over_time(curve: &Curve) -> Profile {
    let memory: Vec<u64> = (curve.steps().iter())
        .map(|step| step.as_ref().map_or(0, |step| step.memory))
        .collect();
    Profile::of_steps(widened(&memory), curve.step(), 0)
}

/// What [`COVERED_PERCENT`] of `held` hold no more than.
fn covering(held: impl Iterator<Item = u64>) -> u64 {
    let mut held: Vec<u64> = held.collect();
    held.sort_unstable();
    let rank = (held.len() * COVERED_PERCENT).div_ceil(100);
    held.get(rank.saturating_sub(1)).copied().unwrap_or(0)
}
