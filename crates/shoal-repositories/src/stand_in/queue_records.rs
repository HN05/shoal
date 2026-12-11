//! An empty agent queue.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;

use crate::daemon::QueueRecords;

/// No agent or job waits in the queue.
pub(super) struct Empty;

impl QueueRecords for Empty {
    fn queues_in(&self, _: &State, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn queues_work_in(&self, _: &State, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }
}
