//! The central prediction of a `shoal run` command without runs of its
//! own: its family's runs, or the repository's commands while its family
//! has no whole runs either. docs/design/queue.md says why these take a
//! median.
use shoal_protocol::runs::EstimateSource;

use super::{
    RunKey,
    calibration::{History, quantile},
    estimates::{Runs, Scope, histories},
};

/// What a run of `key`, which has no runs of its own, is predicted to use,
/// with whose runs say so: the median of its family's latest whole runs,
/// else the median of the central predictions of the repository's
/// commands.
pub(super) fn central<R: Runs + ?Sized>(runs: &R, key: &RunKey) -> Option<(f64, EstimateSource)> {
    if let Some(family) = family_central(runs, key) {
        return Some((family, EstimateSource::Family));
    }
    let median = repository_median(runs);
    median.map(|median| (median, EstimateSource::Repository))
}

/// The central prediction of the runs of the family of `key` as one key's,
/// none for a key without a family.
fn family_central<R: Runs + ?Sized>(runs: &R, key: &RunKey) -> Option<f64> {
    let runs = runs.observed(Scope::Family(key.family()?));
    History(runs.into_iter().map(|run| run.observation).collect()).central()
}

/// The median of the central predictions of the repository's commands.
fn repository_median<R: Runs + ?Sized>(runs: &R) -> Option<f64> {
    let runs = runs.observed(Scope::Commands);
    let centrals: Vec<f64> = (histories(&runs).iter())
        .filter_map(History::central)
        .collect();
    (!centrals.is_empty()).then(|| quantile(centrals, 0.5))
}

#[cfg(test)]
mod tests;
