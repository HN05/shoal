//! The curves of a key's earlier runs, which a running run of the key is
//! matched against. `docs/design/queue.md` gives the rule under Prediction.
use shoal_curves::{Curve, Prediction};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::Estimate;
use shoal_store::State;

use super::{
    RunKey,
    calibration::{CENTRAL_RUNS, OBSERVED_RUNS},
};

/// The curves of the latest whole runs of `key` in `repository` that the
/// OOM killer did not hit, as many as its central prediction reads, the
/// latest first; a run recorded without a curve gives none.
pub fn earlier_curves(state: &State, repository: &RepositoryId, key: &RunKey) -> Vec<Curve> {
    let Some(runs) = key.runs(state, repository) else {
        return Vec::new();
    };
    central_curves((runs.runs.iter()).map(|run| (run.whole && !run.oom_killed, &run.curve)))
}

/// Of `runs`, the latest first, each with whether it ran whole without the
/// OOM killer, the curves [`earlier_curves`] gives.
pub(super) fn central_curves<'a>(runs: impl Iterator<Item = (bool, &'a Curve)>) -> Vec<Curve> {
    runs.filter(|(matches, _)| *matches)
        .take(CENTRAL_RUNS)
        .filter(|(_, curve)| !curve.steps().is_empty())
        .map(|(_, curve)| curve.clone())
        .collect()
}

/// How far the latest runs of `key` in `repository` that a prediction
/// followed used more than it said, as many as its estimate's errors read,
/// stopped runs included: a stopped run used at least that much more.
pub fn earlier_shortfalls(state: &State, repository: &RepositoryId, key: &RunKey) -> Vec<u64> {
    let Some(runs) = key.runs(state, repository) else {
        return Vec::new();
    };
    latest_shortfalls(runs.runs.iter().map(|run| run.shortfall))
}

/// Of the `shortfalls` of runs, the latest first, those
/// [`earlier_shortfalls`] gives.
pub(super) fn latest_shortfalls(shortfalls: impl Iterator<Item = Option<u64>>) -> Vec<u64> {
    shortfalls.take(OBSERVED_RUNS).flatten().collect()
}

/// What a run estimated at `estimate` counts at once `prediction` predicts
/// it: the prediction at one job with its margin, never above the
/// estimate, so a prediction only lowers a reservation.
pub fn predicted(estimate: &Estimate, prediction: &Prediction) -> Predicted {
    let margin = estimate.margin.map_or(0, |margin| margin.memory);
    let memory = prediction.memory(1, margin).min(estimate.memory);
    Predicted {
        memory,
        margin: memory.saturating_sub(prediction.per_unit),
    }
}

/// What a predicted run counts at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Predicted {
    pub memory: u64,
    /// The part of `memory` for how far its key's predictions miss, which
    /// a cap at the estimate lowers.
    pub margin: u64,
}

#[cfg(test)]
mod tests;
