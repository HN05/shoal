//! The estimate of a `shoal run` command, whose central prediction reads
//! its family's runs while its arguments have none, and the repository's
//! commands while its family has no whole runs either. docs/design/queue.md
//! says why these take a median.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};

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
    db: &Connection,
    repository: &RepositoryId,
    command: &CommandKey,
) -> Result<Option<Estimate>> {
    let key = RunKey::Command(command.clone());
    let own = key_history(db, repository, &key)?;
    let central = match own.central() {
        Some(own) => Some((own, EstimateSource::Own)),
        None => fallback(db, repository, &key)?,
    };
    let Some(central) = central else {
        return Ok(None);
    };
    estimated(db, repository, &key, &own, central)
}

/// What a run of `key`, which has no runs of its own, is predicted to use,
/// with whose runs say so.
fn fallback(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
) -> Result<Option<(f64, EstimateSource)>> {
    if let Some(family) = family_central(db, repository, key)? {
        return Ok(Some((family, EstimateSource::Family)));
    }
    let median = repository_median(db, repository)?;
    Ok(median.map(|median| (median, EstimateSource::Repository)))
}

/// The central prediction of the runs of the family of `key` as one key's,
/// none for a key without a family.
fn family_central(db: &Connection, repository: &RepositoryId, key: &RunKey) -> Result<Option<f64>> {
    let Some(family) = key.family() else {
        return Ok(None);
    };
    let runs = observed(db, repository, Scope::Family(family))?;
    Ok(History(runs.into_iter().map(|run| run.observation).collect()).central())
}

/// The median of the central predictions of the commands `repository` has
/// run.
fn repository_median(db: &Connection, repository: &RepositoryId) -> Result<Option<f64>> {
    let runs = observed(db, repository, Scope::Commands)?;
    let centrals: Vec<f64> = (histories(&runs).iter())
        .filter_map(History::central)
        .collect();
    Ok((!centrals.is_empty()).then(|| quantile(centrals, 0.5)))
}

#[cfg(test)]
mod tests;
