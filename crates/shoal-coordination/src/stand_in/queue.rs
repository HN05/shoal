use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use super::Recorded;
use crate::daemon::Queue;
use crate::model::{MemoryAccount, QueueEntry, RunningBuild, UseStep};

impl Queue for Recorded {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn memory_account(&self) -> Option<MemoryAccount> {
        None
    }

    fn machine_use(&self) -> Vec<UseStep> {
        Vec::new()
    }

    fn launch_parents(&self, _: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        HashMap::new()
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Absent.started_launch(entry)
    }
}
