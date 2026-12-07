//! The estimate of a `shoal run` command, whose central prediction reads
//! its family's runs while its arguments have none, and the repository's
//! commands while its family has no whole runs either. docs/design/queue.md
//! says why these take a median.
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};
use shoal_store::State;

use super::{
    RunKey,
    calibration::{History, quantile},
    estimates::{Scope, estimated, histories, key_history, observed},
};

/// What a run of `command` in `repository` is expected to use: the central
/// prediction of its own runs, else the median of its family's latest
/// whole runs, else the median of the central predictions of the
/// repository's commands, with the margin its prediction errors set. None
/// while it is unknown.
pub fn expected_command_memory(
    state: &State,
    repository: &RepositoryId,
    command: &CommandKey,
) -> Option<Estimate> {
    let key = RunKey::Command(command.clone());
    let own = key_history(state, repository, &key);
    let central = match own.central() {
        Some(own) => (own, EstimateSource::Own),
        None => fallback(state, repository, &key)?,
    };
    estimated(state, repository, &key, &own, central)
}

/// What a run of `key`, which has no runs of its own, is predicted to use,
/// with whose runs say so.
fn fallback(
    state: &State,
    repository: &RepositoryId,
    key: &RunKey,
) -> Option<(f64, EstimateSource)> {
    if let Some(family) = family_central(state, repository, key) {
        return Some((family, EstimateSource::Family));
    }
    let median = repository_median(state, repository);
    median.map(|median| (median, EstimateSource::Repository))
}

/// The central prediction of the runs of the family of `key` as one key's,
/// none for a key without a family.
fn family_central(state: &State, repository: &RepositoryId, key: &RunKey) -> Option<f64> {
    let runs = observed(state, repository, Scope::Family(key.family()?));
    History(runs.into_iter().map(|run| run.observation).collect()).central()
}

/// The median of the central predictions of the commands `repository` has
/// run.
fn repository_median(state: &State, repository: &RepositoryId) -> Option<f64> {
    let runs = observed(state, repository, Scope::Commands);
    let centrals: Vec<f64> = (histories(&runs).iter())
        .filter_map(History::central)
        .collect();
    (!centrals.is_empty()).then(|| quantile(centrals, 0.5))
}

#[cfg(test)]
mod tests;
