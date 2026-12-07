use std::collections::BTreeMap;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{Estimate, EstimateSource};
use shoal_store::{Key, State};

use super::{
    BY_FAMILY, BY_REPOSITORY, RunKey, RunKind, RunsKind, StoredRuns, UnixTime,
    calibration::{self, ENOUGH_ERRORS, Errors, History, Observation},
    family_key,
};

/// What a run of `key` in `repository` is expected to use: the central
/// prediction its own runs make, and the margin that its prediction errors
/// set, or else its family's or its repository's. None while it is
/// unknown: before it has run, or while no run of its repository has a
/// prediction error.
pub fn expected_memory(state: &State, repository: &RepositoryId, key: &RunKey) -> Option<Estimate> {
    let own = key_history(state, repository, key);
    let central = own.central()?;
    estimated(state, repository, key, &own, (central, EstimateSource::Own))
}

/// The estimate of a run of `key`, whose own runs tell `own`, predicted at
/// `central` from its source's runs.
pub(super) fn estimated(
    state: &State,
    repository: &RepositoryId,
    key: &RunKey,
    own: &History,
    (central, source): (f64, EstimateSource),
) -> Option<Estimate> {
    let errors = errors(state, repository, key, own)?;
    calibration::estimate(central, source, &errors, own.stopped_share())
}

/// The prediction errors that set the margin of `key`, whose own runs tell
/// `own`: its own once it has [`ENOUGH_ERRORS`], else its family's, else
/// its repository's; none while its repository has none.
fn errors(state: &State, repository: &RepositoryId, key: &RunKey, own: &History) -> Option<Errors> {
    let errors = own.errors();
    if errors.len() >= ENOUGH_ERRORS {
        return Some(Errors {
            errors,
            source: EstimateSource::Own,
        });
    }
    if let Some(family) = key.family() {
        let errors = pooled_errors(&observed(state, repository, Scope::Family(family)));
        if errors.len() >= ENOUGH_ERRORS {
            return Some(Errors {
                errors,
                source: EstimateSource::Family,
            });
        }
    }
    let errors = pooled_errors(&observed(state, repository, Scope::Repository));
    (!errors.is_empty()).then_some(Errors {
        errors,
        source: EstimateSource::Repository,
    })
}

/// Which runs of a repository an estimate reads.
pub(super) enum Scope<'a> {
    Key(&'a RunKey),
    /// The commands of a family.
    Family(Vec<String>),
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
    state: &State,
    repository: &RepositoryId,
    scope: Scope<'_>,
) -> Vec<Observed> {
    let of_repository = || state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository.as_str()));
    let keys: Vec<&StoredRuns> = match &scope {
        Scope::Key(key) => key.runs(state, repository).into_iter().collect(),
        Scope::Family(family) => {
            (state.find::<RunsKind>(&BY_FAMILY, &family_key(repository, family))).collect()
        }
        Scope::Commands => of_repository()
            .filter(|runs| runs.kind == RunKind::Command)
            .collect(),
        Scope::Repository => of_repository().collect(),
    };
    let mut observed: Vec<(UnixTime, Observed)> = Vec::new();
    for runs in keys {
        let key = (runs.kind.as_str().to_owned(), runs.key.text());
        let earliest_first = runs.runs.iter().rev();
        observed.extend(earliest_first.filter_map(|run| {
            let observation = run.observation()?;
            Some((
                run.ended_at,
                Observed {
                    key: key.clone(),
                    observation,
                },
            ))
        }));
    }
    observed.sort_by_key(|(ended_at, _)| *ended_at);
    observed.into_iter().map(|(_, run)| run).collect()
}

/// What the runs of `key` in `repository` tell.
pub(super) fn key_history(state: &State, repository: &RepositoryId, key: &RunKey) -> History {
    let runs = observed(state, repository, Scope::Key(key));
    History::latest(runs.into_iter().map(|run| run.observation).collect())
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
