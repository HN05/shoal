//! The runner's entries in the agent queue.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::QueuedJob;
use shoal_store::Write;

use crate::{Runner, daemon::Records};

impl Runner {
    /// Take `repository_id`'s jobs out of the queue, as once its runner is
    /// turned off; the forge keeps them for other runners.
    pub async fn forget_job_entries(&self, repository_id: &RepositoryId) -> Result<()> {
        let (records, id) = (self.records.clone(), repository_id.to_owned());
        self.store
            .write(move |db| {
                let spaces = records.queue().forget_job_entries(db, &id)?;
                remove_job_spaces(&*records, db, &spaces)
            })
            .await
    }

    /// Delete `repository`'s job entry `id` if it still waits, leaving its
    /// `job` to other runners, returning whether it still waited.
    pub async fn pass_over_job(
        &self,
        id: &QueueEntryId,
        repository: &RepositoryId,
        job: &QueuedJob,
    ) -> Result<bool> {
        let records = self.records.clone();
        let (id, repository, handle) =
            (id.to_owned(), repository.to_owned(), job.job.handle.clone());
        self.store
            .write(move |tx| {
                let space = records.queue().job_space(tx, &id)?;
                let deleted = records.queue().delete_waiting_entry(tx, &id)?;
                if deleted {
                    pass_over(&*records, tx, (&repository, &handle), space.as_ref())?;
                }
                Ok(deleted)
            })
            .await
    }
}

/// Leave `repository`'s job `handle`, whose entry left the queue
/// unclaimed, to other runners, and remove the space its entry named.
pub(super) fn pass_over(
    records: &dyn Records,
    tx: &Write<'_>,
    (repository, handle): (&RepositoryId, &str),
    space: Option<&SpaceId>,
) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO ci_passed_jobs(repository_id,handle) VALUES (?1,?2)",
        params![repository, handle],
    )?;
    remove_job_spaces(records, tx, space)
}

/// Whether the runner passed `repository`'s job `handle` over, leaving it
/// to other runners while the forge lists it.
pub(super) fn passed_over(
    db: &rusqlite::Connection,
    repository: &RepositoryId,
    handle: &str,
) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM ci_passed_jobs WHERE repository_id=?1 AND handle=?2",
        params![repository, handle],
    )
}

/// Remove the spaces of jobs that left the queue unclaimed. A claim keeps
/// the space it took for its job's workspace.
pub(super) fn remove_job_spaces<'a>(
    records: &dyn Records,
    tx: &Write<'_>,
    spaces: impl IntoIterator<Item = &'a SpaceId>,
) -> Result<()> {
    for space in spaces {
        records.spaces().remove_job_space(tx, space)?;
    }
    Ok(())
}
