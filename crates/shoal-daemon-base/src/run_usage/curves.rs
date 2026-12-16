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
    (runs.runs.iter())
        .filter(|run| run.whole && !run.oom_killed)
        .take(CENTRAL_RUNS)
        .filter(|run| !run.curve.steps().is_empty())
        .map(|run| run.curve.clone())
        .collect()
}

/// How far the latest runs of `key` in `repository` that a prediction
/// followed used more than it said, as many as its estimate's errors read,
/// stopped runs included: a stopped run used at least that much more.
pub fn earlier_shortfalls(state: &State, repository: &RepositoryId, key: &RunKey) -> Vec<u64> {
    let Some(runs) = key.runs(state, repository) else {
        return Vec::new();
    };
    (runs.runs.iter())
        .take(OBSERVED_RUNS)
        .filter_map(|run| run.shortfall)
        .collect()
}

/// What a run estimated at `estimate` counts at once `prediction` predicts
/// it: the prediction at one job with its margin, never above the
/// estimate, so a prediction only lowers a reservation.
pub fn predicted_memory(estimate: &Estimate, prediction: &Prediction) -> u64 {
    let margin = estimate.margin.map_or(0, |margin| margin.memory);
    prediction.memory(1, margin).min(estimate.memory)
}

#[cfg(test)]
mod tests;
