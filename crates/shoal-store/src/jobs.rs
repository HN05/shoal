use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::ci::runner::{JobLabels, JobRun, WaitingJob};
use shoal_forge_types::numbers::{JobId, RunId};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueuedJob;

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredJob {
    job: StoredWaitingJob,
    run: JobRun,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    space_ids: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    default_branch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lower_bound: Option<u64>,
}

impl StoredJob {
    pub fn of(job: &QueuedJob) -> Self {
        let QueuedJob {
            job: waiting,
            run,
            space_ids,
            default_branch,
            lower_bound,
        } = job;
        let WaitingJob {
            handle: _,
            id,
            run: run_id,
            name,
            labels,
        } = waiting;
        Self {
            job: StoredWaitingJob {
                id: *id,
                run: *run_id,
                name: name.clone(),
                labels: labels.clone(),
            },
            run: run.clone(),
            space_ids: space_ids.clone(),
            default_branch: *default_branch,
            lower_bound: *lower_bound,
        }
    }

    pub fn into_job(self, handle: String) -> QueuedJob {
        let Self {
            job,
            run,
            space_ids,
            default_branch,
            lower_bound,
        } = self;
        let StoredWaitingJob {
            id,
            run: run_id,
            name,
            labels,
        } = job;
        QueuedJob {
            job: WaitingJob {
                handle,
                id,
                run: run_id,
                name,
                labels,
            },
            run,
            space_ids,
            default_branch,
            lower_bound,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWaitingJob {
    id: JobId,
    run: RunId,
    name: String,
    labels: JobLabels,
}

#[cfg(test)]
pub(crate) mod tests;
