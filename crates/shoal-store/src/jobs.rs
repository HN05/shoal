//! How a row keeps a CI job of the runner, as the agent queue's job entries
//! and the runner's claimed jobs do: its handle, which tells one attempt of
//! the job from another, apart from the rest, a [`StoredJob`].
use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::ci::runner::{JobRun, WaitingJob};
use shoal_forge_types::numbers::{JobId, RunId};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueuedJob;

use crate::records::Json;

crate::stored_record! {
    /// A job of the runner, as the agent queue's job entries keep it.
    pub JobRecord(StoredJob) in agent_queue.job;
    samples = tests::samples();
}

/// The columns that keep a job.
pub struct JobColumns {
    pub handle: String,
    pub job: Json<JobRecord>,
}

impl JobColumns {
    /// The columns that keep `job`.
    pub fn of(job: &QueuedJob) -> Self {
        Self {
            handle: job.job.handle.clone(),
            job: Json::new(StoredJob::of(job)),
        }
    }
}

/// The job `row` keeps, if it keeps one.
pub fn queued_job(row: &Row<'_>) -> rusqlite::Result<Option<QueuedJob>> {
    let Some(stored) = row.get::<_, Option<Json<JobRecord>>>("job")? else {
        return Ok(None);
    };
    Ok(Some(stored.into_inner().into_job(row.get("handle")?)))
}

/// The job `row` keeps, which a job's entry and a claimed job must.
pub fn job(row: &Row<'_>) -> rusqlite::Result<QueuedJob> {
    queued_job(row)?.ok_or_else(|| {
        let index = row.as_ref().column_index("job").unwrap_or_default();
        rusqlite::Error::InvalidColumnType(index, "job".into(), rusqlite::types::Type::Null)
    })
}

/// What a row keeps as JSON of a [`QueuedJob`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredJob {
    job: StoredWaitingJob,
    run: JobRun,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    space_ids: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    default_branch: bool,
}

impl StoredJob {
    /// What a row keeps of `job` beside its handle.
    pub fn of(job: &QueuedJob) -> Self {
        let QueuedJob {
            job: waiting,
            run,
            space_ids,
            default_branch,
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
        }
    }

    /// The job this keeps, whose handle is `handle`.
    pub fn into_job(self, handle: String) -> QueuedJob {
        let Self {
            job,
            run,
            space_ids,
            default_branch,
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
        }
    }
}

/// What a row keeps as JSON of a [`WaitingJob`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWaitingJob {
    id: JobId,
    run: RunId,
    name: String,
    labels: Vec<String>,
}

#[cfg(test)]
mod tests;
