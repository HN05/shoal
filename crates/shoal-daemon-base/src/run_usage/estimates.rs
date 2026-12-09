use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{Estimate, EstimateSource};
use shoal_store::records::Json;

use super::{
    FamilyRecord, RunKey, RunRecord,
    calibration::{self, ENOUGH_ERRORS, Errors, History, Observation},
};

/// What a run of `key` in `repository` is expected to use: the central
/// prediction its own runs make, and the margin that its prediction errors
/// set, or else its family's or its repository's. None while it is
/// unknown: before it has run, or while no run of its repository has a
/// prediction error.
pub fn expected_memory(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
) -> Result<Option<Estimate>> {
    let own = key_history(db, repository, key)?;
    let Some(central) = own.central() else {
        return Ok(None);
    };
    estimated(db, repository, key, &own, (central, EstimateSource::Own))
}

/// The estimate of a run of `key`, whose own runs tell `own`, predicted at
/// `central` from its source's runs.
pub(super) fn estimated(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
    own: &History,
    (central, source): (f64, EstimateSource),
) -> Result<Option<Estimate>> {
    let Some(errors) = errors(db, repository, key, own)? else {
        return Ok(None);
    };
    Ok(calibration::estimate(
        central,
        source,
        &errors,
        own.stopped_share(),
    ))
}

/// The prediction errors that set the margin of `key`, whose own runs tell
/// `own`: its own once it has [`ENOUGH_ERRORS`], else its family's, else
/// its repository's; none while its repository has none.
fn errors(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
    own: &History,
) -> Result<Option<Errors>> {
    let errors = own.errors();
    if errors.len() >= ENOUGH_ERRORS {
        return Ok(Some(Errors {
            errors,
            source: EstimateSource::Own,
        }));
    }
    if let Some(family) = key.family() {
        let errors = pooled_errors(&observed(db, repository, Scope::Family(family))?);
        if errors.len() >= ENOUGH_ERRORS {
            return Ok(Some(Errors {
                errors,
                source: EstimateSource::Family,
            }));
        }
    }
    let errors = pooled_errors(&observed(db, repository, Scope::Repository)?);
    Ok((!errors.is_empty()).then_some(Errors {
        errors,
        source: EstimateSource::Repository,
    }))
}

/// Which runs of a repository an estimate reads.
pub(super) enum Scope<'a> {
    Key(&'a RunKey),
    /// The commands of a family.
    Family(Json<FamilyRecord>),
    /// Its commands.
    Commands,
    /// All of them.
    Repository,
}

/// A run an estimate reads: its key, as its kind and text, and what it
/// tells.
pub(super) struct Observed {
    key: (String, String),
    pub(super) observation: Observation,
}

/// What the runs of `repository` within `scope` tell, the earliest first.
pub(super) fn observed(
    db: &Connection,
    repository: &RepositoryId,
    scope: Scope<'_>,
) -> Result<Vec<Observed>> {
    let (stored, kind);
    let (filter, parameters): (&str, Vec<&dyn rusqlite::ToSql>) = match &scope {
        Scope::Key(key) => {
            (stored, kind) = (key.stored(), key.kind());
            ("AND kind=?2 AND key=?3", vec![repository, &kind, &stored])
        }
        Scope::Family(family) => ("AND family=?2", vec![repository, family]),
        Scope::Commands => ("AND kind='command'", vec![repository]),
        Scope::Repository => ("", vec![repository]),
    };
    let mut statement = db.prepare(&format!(
        "SELECT kind, key, whole, oom_killed, record FROM run_usage
         WHERE repository_id=?1 {filter} ORDER BY ended_at, rowid"
    ))?;
    let rows = statement.query_map(&*parameters, |row| {
        let run = row.get::<_, Json<RunRecord>>(4)?.into_inner();
        let observation = Observation::of(run.peak_memory, row.get(2)?, row.get(3)?, run.stop);
        Ok((row.get(0)?, row.get(1)?, observation))
    })?;
    let mut observed = Vec::new();
    for row in rows {
        if let (kind, key, Some(observation)) = row? {
            observed.push(Observed {
                key: (kind, key),
                observation,
            });
        }
    }
    Ok(observed)
}

/// What the runs of `key` in `repository` tell.
pub(super) fn key_history(
    db: &Connection,
    repository: &RepositoryId,
    key: &RunKey,
) -> Result<History> {
    let runs = observed(db, repository, Scope::Key(key))?;
    Ok(History::latest(
        runs.into_iter().map(|run| run.observation).collect(),
    ))
}

/// The history of each key of `runs`.
pub(super) fn histories(runs: &[Observed]) -> Vec<History> {
    let mut histories: BTreeMap<&(String, String), History> = BTreeMap::new();
    for run in runs {
        histories
            .entry(&run.key)
            .or_default()
            .0
            .push(run.observation);
    }
    (histories.into_values())
        .map(|history| History::latest(history.0))
        .collect()
}

/// The prediction errors of every key of `runs`, each against its own
/// earlier runs.
fn pooled_errors(runs: &[Observed]) -> Vec<f64> {
    (histories(runs).iter()).flat_map(History::errors).collect()
}
