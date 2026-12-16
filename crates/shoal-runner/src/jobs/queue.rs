//! The runner's entries in the agent queue.
use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::QueuedJob;
use shoal_store::{State, Write};
use std::collections::HashSet;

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
                let space = records.queue().job_space(&tx.state(), &id);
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
    super::passed_over::pass(tx, repository, handle);
    remove_job_spaces(records, tx, space)
}

/// Whether the runner passed `repository`'s job `handle` over, leaving it
/// to other runners while the forge lists it.
pub(super) fn passed_over(state: &State, repository: &RepositoryId, handle: &str) -> bool {
    super::passed_over::passed(state, repository, handle)
}

/// Remove the spaces of jobs that left the queue unclaimed. A claim keeps
/// the space it took for its job's workspace or runs its job in, which the
/// claim's own end removes.
pub(super) fn remove_job_spaces<'a>(
    records: &dyn Records,
    tx: &Write<'_>,
    spaces: impl IntoIterator<Item = &'a SpaceId>,
) -> Result<()> {
    let state = tx.state();
    let claimed: HashSet<&SpaceId> = super::claimed::records::spaces(&state).collect();
    for space in spaces.into_iter().filter(|space| !claimed.contains(space)) {
        records.spaces().remove_job_space(tx, space)?;
    }
    Ok(())
}
