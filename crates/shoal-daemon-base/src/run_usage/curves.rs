//! The curves of a key's earlier runs, which a running run of the key is
//! matched against. `docs/design/queue.md` gives the rule under Prediction.
use shoal_curves::{Curve, Prediction};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_protocol::runs::Estimate;
use shoal_store::State;

use super::{
    RunKey,
    calibration::{
        CENTRAL_RUNS, COVERED, OBSERVED_RUNS, enough_errors, once_per_request, overrun_bound,
    },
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

/// The bytes the predictions of `key` in `repository` miss by, as
/// [`missed_by`] reads its runs.
pub fn predictions_miss_by(state: &State, repository: &RepositoryId, key: &RunKey) -> Option<u64> {
    let runs = key.runs(state, repository)?;
    let shortfalls: Vec<Shortfall> = (runs.runs.iter())
        .map(|run| Shortfall::new(run.shortfall, run.request.clone()))
        .collect();
    missed_by(&shortfalls)
}

/// How far a run that a prediction followed used more than it said, with
/// the request it ran for.
#[derive(Debug, Clone)]
pub(super) struct Shortfall {
    bytes: Option<u64>,
    request: Option<ExecutionId>,
}

impl Shortfall {
    pub(super) fn new(bytes: Option<u64>, request: Option<ExecutionId>) -> Self {
        Self { bytes, request }
    }
}

/// Of the shortfalls of runs, the latest first, the bytes [`COVERED`] of
/// the latest [`OBSERVED_RUNS`]' requests used beyond their predictions at
/// most, each request once at its largest, stopped runs included, since a
/// stopped run used at least that much more; none while fewer than
/// [enough](enough_errors) requests have one for that quantile. A request's reruns after a
/// stop repeat its work, so they tell of it once, and one request that
/// used far more than any other sets no margin of the runs after it.
pub(super) fn missed_by<'a>(shortfalls: impl IntoIterator<Item = &'a Shortfall>) -> Option<u64> {
    let known = (shortfalls.into_iter().take(OBSERVED_RUNS))
        .filter_map(|run| Some((run.request.as_ref(), run.bytes? as f64)));
    let misses = once_per_request(known);
    if misses.len() < enough_errors(COVERED) {
        return None;
    }
    overrun_bound(misses).map(|bound| bound as u64)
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
