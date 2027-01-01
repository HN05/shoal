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

pub fn earlier_curves(state: &State, repository: &RepositoryId, key: &RunKey) -> Vec<Curve> {
    let Some(runs) = key.runs(state, repository) else {
        return Vec::new();
    };
    central_curves((runs.runs.iter()).map(|run| (run.whole && !run.oom_killed, &run.curve)))
}

pub(super) fn central_curves<'a>(runs: impl Iterator<Item = (bool, &'a Curve)>) -> Vec<Curve> {
    runs.filter(|(matches, _)| *matches)
        .take(CENTRAL_RUNS)
        .filter(|(_, curve)| !curve.steps().is_empty())
        .map(|(_, curve)| curve.clone())
        .collect()
}

pub fn predictions_miss_by(state: &State, repository: &RepositoryId, key: &RunKey) -> Option<u64> {
    let runs = key.runs(state, repository)?;
    let shortfalls: Vec<Shortfall> = (runs.runs.iter())
        .map(|run| Shortfall::new(run.shortfall, run.request.clone()))
        .collect();
    missed_by(&shortfalls)
}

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

pub(super) fn missed_by<'a>(shortfalls: impl IntoIterator<Item = &'a Shortfall>) -> Option<u64> {
    let known = (shortfalls.into_iter().take(OBSERVED_RUNS))
        .filter_map(|run| Some((run.request.as_ref(), run.bytes? as f64)));
    let misses = once_per_request(known);
    if misses.len() < enough_errors(COVERED) {
        return None;
    }
    overrun_bound(misses).map(|bound| bound as u64)
}

pub fn predicted(estimate: &Estimate, prediction: &Prediction) -> Predicted {
    let margin = estimate.margin.map_or(0, |margin| margin.memory);
    let memory = prediction.memory(1, margin).min(estimate.memory);
    Predicted {
        memory,
        margin: memory.saturating_sub(prediction.per_unit),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Predicted {
    pub memory: u64,
    pub margin: u64,
}

#[cfg(test)]
mod tests;
