use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;

use crate::daemon::QueueRecords;

pub(super) struct Empty;

impl QueueRecords for Empty {
    fn queues_in(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }

    fn queues_work_in(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }
}
