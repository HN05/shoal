use shoal_protocol::runs::EstimateSource;

use super::{
    RunKey,
    calibration::{History, Measure, quantile},
    estimates::{Runs, Scope, histories},
};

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

fn family_central<R: Runs + ?Sized>(runs: &R, key: &RunKey, measure: Measure) -> Option<f64> {
    let runs = runs.observed(Scope::Family(key.family()?), measure);
    History::of(runs.into_iter().map(|run| run.observation)).central(None)
}

fn repository_median<R: Runs + ?Sized>(runs: &R, measure: Measure) -> Option<f64> {
    let runs = runs.observed(Scope::Commands, measure);
    let centrals: Vec<f64> = (histories(&runs).iter())
        .filter_map(|history| history.central(None))
        .collect();
    (!centrals.is_empty()).then(|| quantile(centrals, 0.5))
}

#[cfg(test)]
mod tests;
