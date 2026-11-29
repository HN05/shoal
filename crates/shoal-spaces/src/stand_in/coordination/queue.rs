//! The agent queue as coordination reads it, for the tests that queue no
//! agent.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueueEntry;

/// An agent queue that holds no entry.
pub(crate) struct Empty;

impl shoal_coordination::daemon::Queue for Empty {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        shoal_coordination::daemon::Queue::launch_parents(&Absent, entries)
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        shoal_coordination::daemon::Queue::started_launch(&Absent, entry)
    }
}
