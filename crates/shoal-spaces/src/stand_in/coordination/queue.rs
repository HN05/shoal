use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{MemoryAccount, QueueEntry, RunningBuild, UseStep};

pub(crate) struct Empty;

impl shoal_coordination::daemon::Queue for Empty {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn memory_account(&self) -> Option<MemoryAccount> {
        shoal_coordination::daemon::Queue::memory_account(&Absent)
    }

    fn machine_use(&self) -> Vec<UseStep> {
        shoal_coordination::daemon::Queue::machine_use(&Absent)
    }

    fn launch_parents(&self, _: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        HashMap::new()
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        shoal_coordination::daemon::Queue::started_launch(&Absent, entry)
    }
}
