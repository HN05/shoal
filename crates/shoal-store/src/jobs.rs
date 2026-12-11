//! How a record keeps a CI job of the runner, as the agent queue's job
//! entries do: its handle, which tells one attempt of the job from another,
//! apart from the rest, a [`StoredJob`].
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::ci::runner::{JobRun, WaitingJob};
use shoal_forge_types::numbers::{JobId, RunId};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueuedJob;

/// What a record keeps of a [`QueuedJob`] beside its handle.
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
    /// What a record keeps of `job` beside its handle.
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

    /// The job this keeps, whose handle is `handle`.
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

/// What a record keeps of a [`WaitingJob`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWaitingJob {
    id: JobId,
    run: RunId,
    name: String,
    labels: Vec<String>,
}

#[cfg(test)]
pub(crate) mod tests;
