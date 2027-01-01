use std::collections::BTreeMap;

use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource};
use shoal_store::State;

use super::{
    RunKey,
    calibration::{
        self, COVERED, Errors, History, Measure, Observation, Part, Sample, enough_errors,
    },
    commands,
};

pub(super) mod stored;

pub fn expected_memory(
    state: &State,
    repository: &RepositoryId,
    key: &RunKey,
    rerun_of: Option<&ExecutionId>,
) -> Option<Estimate> {
    estimate(&stored::Stored { state, repository }, key, rerun_of)
}

pub fn expected_command_memory(
    state: &State,
    repository: &RepositoryId,
    command: &CommandKey,
    rerun_of: Option<&ExecutionId>,
) -> Option<Estimate> {
    expected_memory(
        state,
        repository,
        &RunKey::Command(command.clone()),
        rerun_of,
    )
}

pub(super) trait Runs {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed>;
}

pub(super) enum Scope<'a> {
    Key(&'a RunKey),
    Family(Vec<String>),
    Commands,
    Fallback(&'a RunKey),
}

impl Scope<'_> {
    pub(super) fn holds(&self, key: &RunKey) -> bool {
        match self {
            Self::Key(own) => *own == key,
            Self::Family(family) => key.family().as_ref() == Some(family),
            Self::Commands => matches!(key, RunKey::Command(_)),
            Self::Fallback(own) => own.borrows_from(&key.stored()),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Observed {
    pub(super) key: (String, String),
    pub(super) observation: Observation,
    pub(super) jobs: Option<u32>,
    pub(super) request: Option<ExecutionId>,
}

impl Observed {
    fn sample(self) -> Sample {
        Sample {
            observation: self.observation,
            request: self.request,
        }
    }
}

pub(super) fn estimate<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    rerun_of: Option<&ExecutionId>,
) -> Option<Estimate> {
    let memory = calibrated(runs, key, Measure::Memory, rerun_of)?;
    let duration = calibrated(runs, key, Measure::Duration, rerun_of);
    Some(calibration::estimate(memory, duration))
}

fn calibrated<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    measure: Measure,
    rerun_of: Option<&ExecutionId>,
) -> Option<Part> {
    let own = key_history(runs, key, measure);
    let (central, source) = match (own.central(rerun_of), key) {
        (Some(own), _) => (own, EstimateSource::Own),
        (None, RunKey::Command(_)) => commands::central(runs, key, measure)?,
        (None, RunKey::CiJob { .. } | RunKey::SeedBuild { .. }) => return None,
    };
    let errors = errors(runs, key, &own, measure)?;
    calibration::part(measure, central, source, &errors)
}

fn errors<R: Runs + ?Sized>(
    runs: &R,
    key: &RunKey,
    own: &History,
    measure: Measure,
) -> Option<Errors> {
    let enough = enough_errors(COVERED);
    let errors = own.errors(measure);
    if errors.len() >= enough {
        return Some(Errors {
            errors,
            source: EstimateSource::Own,
        });
    }
    if let Some(family) = key.family() {
        let errors = pooled_errors(&runs.observed(Scope::Family(family), measure), measure);
        if errors.len() >= enough {
            return Some(Errors {
                errors,
                source: EstimateSource::Family,
            });
        }
    }
    let errors = pooled_errors(&runs.observed(Scope::Fallback(key), measure), measure);
    (!errors.is_empty()).then_some(Errors {
        errors,
        source: EstimateSource::Repository,
    })
}

pub(super) fn key_history<R: Runs + ?Sized>(runs: &R, key: &RunKey, measure: Measure) -> History {
    let runs = runs.observed(Scope::Key(key), measure);
    History::latest(runs.into_iter().map(Observed::sample).collect())
}

pub(super) fn histories(runs: &[Observed]) -> Vec<History> {
    let mut histories: BTreeMap<&(String, String), History> = BTreeMap::new();
    for run in runs {
        histories
            .entry(&run.key)
            .or_default()
            .0
            .push(run.clone().sample());
    }
    (histories.into_values())
        .map(|history| History::latest(history.0))
        .collect()
}

fn pooled_errors(runs: &[Observed], measure: Measure) -> Vec<f64> {
    (histories(runs).iter())
        .flat_map(|history| history.errors(measure))
        .collect()
}
