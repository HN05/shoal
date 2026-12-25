//! The central predictions of a `shoal run` command without runs of its
//! own: its family's runs, or the repository's commands while its family
//! has no whole runs either. docs/design/queue.md says why these take a
//! median.
use shoal_protocol::runs::EstimateSource;

use super::{
    RunKey,
    calibration::{History, Measure, quantile},
    estimates::{Runs, Scope, histories},
};

/// What the `measure` of a run of `key`, which has no runs of its own, is
/// predicted to be, with whose runs say so: the median of its family's
/// latest whole runs, else the median of the central predictions of the
/// repository's commands.
pub(super) fn central<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    measure: Measure,
) -> Option<(f64, EstimateSource)> {
    if let Some(family) = family_central(runs, key, measure) {
        return Some((family, EstimateSource::Family));
    }
    let median = repository_median(runs, measure);
    median.map(|median| (median, EstimateSource::Repository))
}

/// The central prediction of the `measure` of the runs of the family of
/// `key` as one key's, none for a key without a family.
fn family_central<R: Runs + ?Sized>(runs: &R, key: &RunKey, measure: Measure) -> Option<f64> {
    let runs = runs.observed(Scope::Family(key.family()?), measure);
    History::of(runs.into_iter().map(|run| run.observation)).central(None)
}

/// The median of the central predictions of the `measure` of the
/// repository's commands.
fn repository_median<R: Runs + ?Sized>(runs: &R, measure: Measure) -> Option<f64> {
    let runs = runs.observed(Scope::Commands, measure);
    let centrals: Vec<f64> = (histories(&runs).iter())
        .filter_map(|history| history.central(None))
        .collect();
    (!centrals.is_empty()).then(|| quantile(centrals, 0.5))
}

#[cfg(test)]
mod tests;
