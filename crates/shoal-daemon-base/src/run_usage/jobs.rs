//! What a key's recorded runs say of its jobs under a jobserver.
//! `docs/design/queue.md` says how admission counts a build by its jobs.
use shoal_curves::Curve;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::EstimateSource;
use shoal_store::{Key, State};

use super::{BY_REPOSITORY, RunKey, RunsKind};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Jobs {
    pub job_cost: Option<RecordedJobCost>,
    /// None while no run ran under a jobserver.
    pub ever_ran_two_jobs: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedJobCost {
    pub bytes: u64,
    pub source: EstimateSource,
}

pub fn expected_jobs(state: &State, repository: &RepositoryId, key: &RunKey) -> Jobs {
    let own = key.runs(state, repository).into_iter();
    let own: Vec<&Curve> = own
        .flat_map(|runs| runs.runs.iter().map(|run| &run.curve))
        .collect();
    let repository = (state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository.as_str())))
        .flat_map(|runs| runs.runs.iter().map(|run| &run.curve));
    jobs_of(&own, repository)
}

/// A job costs the most a job of the key's runs held, else of its
/// repository's.
fn jobs_of<'a>(own: &[&Curve], repository: impl Iterator<Item = &'a Curve>) -> Jobs {
    let most = |curves: &mut dyn Iterator<Item = &Curve>| {
        curves.filter_map(|curve| curve.most_per_job()).max()
    };
    let cost = match most(&mut own.iter().copied()) {
        Some(bytes) => Some((bytes, EstimateSource::Own)),
        None => most(&mut { repository }).map(|bytes| (bytes, EstimateSource::Repository)),
    };
    let ever_ran_two_jobs = (own.iter())
        .filter_map(|curve| curve.most_jobs())
        .max()
        .map(|jobs| jobs > 1);
    Jobs {
        job_cost: cost.map(|(bytes, source)| RecordedJobCost { bytes, source }),
        ever_ran_two_jobs,
    }
}

#[cfg(test)]
mod tests;
