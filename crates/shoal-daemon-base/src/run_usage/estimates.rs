use std::collections::BTreeMap;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};
use shoal_store::State;

use super::{
    RunKey,
    calibration::{self, ENOUGH_ERRORS, Errors, History, Measure, Observation, Part},
    commands,
};

pub(super) mod stored;

/// What a run of `key` in `repository` is expected to use and how long it
/// is expected to take, as [`estimate`] says from the runs the store keeps.
pub fn expected_memory(state: &State, repository: &RepositoryId, key: &RunKey) -> Option<Estimate> {
    estimate(&stored::Stored { state, repository }, key)
}

/// What a run of `command` in `repository` is expected to use and how long
/// it is expected to take, as [`estimate`] says from the runs the store
/// keeps.
pub fn expected_command_memory(
    state: &State,
    repository: &RepositoryId,
    command: &CommandKey,
) -> Option<Estimate> {
    expected_memory(state, repository, &RunKey::Command(command.clone()))
}

/// The runs of one repository an estimate reads.
pub(super) trait Runs {
    /// What the runs within `scope` tell of `measure`, the earliest first.
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed>;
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

impl Scope<'_> {
    /// Whether the runs of `key` lie within it.
    pub(super) fn holds(&self, key: &RunKey) -> bool {
        match self {
            Self::Key(own) => *own == key,
            Self::Family(family) => key.family().as_ref() == Some(family),
            Self::Commands => matches!(key, RunKey::Command(_)),
            Self::Repository => true,
        }
    }
}

/// A run an estimate reads: its key, as its kind and text, what it tells
/// and the most jobs Shoal let it run at once, where it set them.
#[derive(Debug, Clone)]
pub(super) struct Observed {
    pub(super) key: (String, String),
    pub(super) observation: Observation,
    pub(super) jobs: Option<u32>,
}

/// What a run of `key` is expected to use and how long it is expected to
/// take, from the repository's `runs`, as [`calibrated`] predicts each.
/// None while its memory is unknown.
pub(super) fn estimate<R: Runs + ?Sized>(runs: &R, key: &RunKey) -> Option<Estimate> {
    let memory = calibrated(runs, key, Measure::Memory)?;
    let duration = calibrated(runs, key, Measure::Duration);
    Some(calibration::estimate(memory, duration))
}

/// The `measure` of a run of `key`, from the repository's `runs`. The
/// central prediction comes from its own runs, or for a command without
/// any from its family's or its repository's. The margin comes from its
/// prediction errors, else its family's, else its repository's. None while
/// it is unknown: before it has run, or while no run of its repository has
/// a prediction error.
fn calibrated<R: Runs + ?Sized>(runs: &R, key: &RunKey, measure: Measure) -> Option<Part> {
    let own = key_history(runs, key, measure);
    let (central, source) = match (own.central(), key) {
        (Some(own), _) => (own, EstimateSource::Own),
        (None, RunKey::Command(_)) => commands::central(runs, key, measure)?,
        (None, RunKey::CiJob { .. } | RunKey::SeedBuild) => return None,
    };
    let errors = errors(runs, key, &own, measure)?;
    calibration::part(measure, central, source, &errors)
}

/// The prediction errors that set the margin of `key`'s `measure`, whose
/// own runs tell `own`: its own once it has [`ENOUGH_ERRORS`], else its
/// family's, else its repository's; none while its repository has none.
fn errors<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    own: &History,
    measure: Measure,
) -> Option<Errors> {
    let errors = own.errors(measure);
    if errors.len() >= ENOUGH_ERRORS {
        return Some(Errors {
            errors,
            source: EstimateSource::Own,
        });
    }
    if let Some(family) = key.family() {
        let errors = pooled_errors(&runs.observed(Scope::Family(family), measure), measure);
        if errors.len() >= ENOUGH_ERRORS {
            return Some(Errors {
                errors,
                source: EstimateSource::Family,
            });
        }
    }
    let errors = pooled_errors(&runs.observed(Scope::Repository, measure), measure);
    (!errors.is_empty()).then_some(Errors {
        errors,
        source: EstimateSource::Repository,
    })
}

/// What the runs of `key` tell of `measure`.
pub(super) fn key_history<R: Runs + ?Sized>(runs: &R, key: &RunKey, measure: Measure) -> History {
    let runs = runs.observed(Scope::Key(key), measure);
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

/// The prediction errors of `measure` of every key of `runs`, each
/// against its own earlier runs.
fn pooled_errors(runs: &[Observed], measure: Measure) -> Vec<f64> {
    (histories(runs).iter())
        .flat_map(|history| history.errors(measure))
        .collect()
}
