use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::{items::reference::ItemRef, numbers::JobId};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::time::UnixTime;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// A job Shoal stopped, which waits to rerun while its repository stays.
    pub(crate) StoppedJobKind(StoredJob) kind ci_job_reruns {
        const REFERENCES: &'static [Reference<StoredJob>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |job| Some(Key::new(job.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredJob>] = &[BY_REPOSITORY];

        fn key(job: &StoredJob) -> Key {
            job_key(&job.run, job.id)
        }
    }
    schema = crate::SCHEMA;
    writer = StoppedJobWriter;
    samples = tests::jobs();
}

const BY_REPOSITORY: Index<StoredJob> = Index {
    name: "by_repository",
    key: |job| Some(Key::new(job.repository_id.as_str())),
};

fn job_key(run: &ItemRef, id: JobId) -> Key {
    Key::of(&[&run.to_string(), &id.to_string()])
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredJob {
    run: ItemRef,
    id: JobId,
    repository_id: RepositoryId,
    name: String,
    stopped_at: UnixTime,
    cut_off_by: Option<String>,
    handle: Option<String>,
}

/// A job Shoal ended, waiting to rerun.
pub struct StoppedJob {
    pub run: ItemRef,
    pub id: JobId,
    pub handle: Option<String>,
    pub name: String,
    pub repository_id: RepositoryId,
    pub stopped_at: UnixTime,
    /// What cut it off, which its rerun tells the user; none for a stop of
    /// load protection's.
    pub cut_off_by: Option<String>,
}

/// Keep `job` to rerun, in place of an earlier stop of the same job.
pub fn keep(tx: &Write<'_>, job: &StoppedJob) -> Result<()> {
    let stored = StoredJob {
        run: job.run.clone(),
        id: job.id,
        repository_id: job.repository_id.clone(),
        handle: job.handle.clone(),
        name: job.name.clone(),
        stopped_at: job.stopped_at,
        cut_off_by: job.cut_off_by.clone(),
    };
    tx.put(&StoppedJobWriter::new(), stored);
    Ok(())
}

pub fn stopped(state: &State) -> Vec<StoppedJob> {
    let jobs = state.all::<StoppedJobKind>().map(|job| StoppedJob {
        run: job.run.clone(),
        id: job.id,
        handle: job.handle.clone(),
        name: job.name.clone(),
        repository_id: job.repository_id.clone(),
        stopped_at: job.stopped_at,
        cut_off_by: job.cut_off_by.clone(),
    });
    jobs.collect()
}

/// Whether a job of `repository` waits to rerun.
pub fn reruns_in(state: &State, repository: &RepositoryId) -> bool {
    let key = Key::new(repository.as_str());
    state
        .find::<StoppedJobKind>(&BY_REPOSITORY, &key)
        .next()
        .is_some()
}

pub(super) fn forget(tx: &Write<'_>, job: &StoppedJob) -> Result<()> {
    let key = job_key(&job.run, job.id);
    let state = tx.state();
    let stopped = state.get::<StoppedJobKind>(&key);
    if stopped.is_some_and(|stored| {
        stored.repository_id == job.repository_id && stored.handle == job.handle
    }) {
        tx.remove(&StoppedJobWriter::new(), &key);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
