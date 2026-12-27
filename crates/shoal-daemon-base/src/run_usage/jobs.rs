//! What a key's recorded runs say of its jobs under a jobserver.
//! `docs/design/queue.md` says how admission counts a build by its jobs.
use shoal_curves::{Curve, FifoUse};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_protocol::runs::EstimateSource;
use shoal_store::{Key, State};

use super::{
    BY_REPOSITORY, RunKey, RunsKind,
    estimates::{Runs, stored::Stored},
    job_model::{JobModel, job_model},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Jobs {
    /// What a job costs past the jobs `model` read.
    pub job_cost: Option<RecordedJobCost>,
    /// None while no run showed either.
    pub reads_fifo: Option<bool>,
    pub model: Option<JobModel>,
    /// What a running build's prediction says of it from now on.
    pub prediction: Option<shoal_curves::Prediction>,
}

impl Jobs {
    /// What admission counts a build with a model at `jobs` at, none
    /// without one.
    pub fn counted(&self, jobs: u32) -> Option<u64> {
        let (model, cost) = (self.model?, self.job_cost?);
        Some(model.counted(jobs, cost.bytes))
    }

    /// Its job cost no more than `central`, its key's central estimate:
    /// one job holds no more than its whole run, whichever key's runs
    /// recorded the job cost.
    pub fn capped_at(self, central: u64) -> Self {
        let job_cost = (self.job_cost).map(|cost| RecordedJobCost {
            bytes: cost.bytes.min(central),
            ..cost
        });
        Self { job_cost, ..self }
    }

    /// What a running build costs once `prediction` predicts it: each
    /// job no more than the prediction says.
    pub fn predicted(self, prediction: shoal_curves::Prediction) -> Self {
        let job_cost = (self.job_cost).map(|cost| RecordedJobCost {
            bytes: cost.bytes.min(prediction.per_unit),
            ..cost
        });
        Self {
            job_cost,
            prediction: Some(prediction),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedJobCost {
    pub bytes: u64,
    pub source: EstimateSource,
}

/// What the runs of `key` in `repository_id` say of the jobs of a run that
/// reruns the request whose first run was `rerun_of`, if any.
pub fn expected_jobs(
    state: &State,
    repository_id: &RepositoryId,
    key: &RunKey,
    rerun_of: Option<&ExecutionId>,
) -> Jobs {
    let runs = Stored {
        state,
        repository: repository_id,
    };
    jobs_from(state, repository_id, key, (&runs, rerun_of))
}

/// What the curves the store keeps say of `key`'s jobs, with the model
/// `runs` make for a run that reruns the request whose first run was
/// `rerun_of`, if any.
pub(super) fn jobs_from<R: Runs + ?Sized>(
    state: &State,
    repository_id: &RepositoryId,
    key: &RunKey,
    (runs, rerun_of): (&R, Option<&ExecutionId>),
) -> Jobs {
    let own = key.runs(state, repository_id).into_iter();
    let own: Vec<&Curve> = own
        .flat_map(|runs| runs.runs.iter().map(|run| &run.curve))
        .collect();
    let repository = (state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository_id.as_str())))
        .filter(|runs| key.borrows_from(&runs.key))
        .flat_map(|runs| runs.runs.iter().map(|run| &run.curve));
    Jobs {
        model: job_model(runs, key, rerun_of),
        ..jobs_of(&own, repository)
    }
}

/// A job costs the most a job of the key's runs held, else of
/// `repository`'s.
fn jobs_of<'a>(own: &[&Curve], repository: impl Iterator<Item = &'a Curve>) -> Jobs {
    let most = |curves: &mut dyn Iterator<Item = &Curve>| {
        curves.filter_map(|curve| curve.most_per_job()).max()
    };
    let cost = match most(&mut own.iter().copied()) {
        Some(bytes) => Some((bytes, EstimateSource::Own)),
        None => most(&mut { repository }).map(|bytes| (bytes, EstimateSource::Repository)),
    };
    let fifo = FifoUse::of_run(own.iter().map(|curve| curve.fifo_use()));
    let reads_fifo = match fifo {
        FifoUse::Read => Some(true),
        FifoUse::Ignored => Some(false),
        FifoUse::Unknown => None,
    };
    Jobs {
        job_cost: cost.map(|(bytes, source)| RecordedJobCost { bytes, source }),
        reads_fifo,
        model: None,
        prediction: None,
    }
}

#[cfg(test)]
mod tests;
