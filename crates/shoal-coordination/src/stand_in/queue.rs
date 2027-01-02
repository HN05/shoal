use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

use super::Recorded;
use crate::daemon::Queue;
use crate::model::{PoolBid, QueueEntry, RunningBuild};

impl Queue for Recorded {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        Ok(Vec::new())
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn pool_bids(&self) -> BoxFuture<'_, Result<Vec<PoolBid>>> {
        Box::pin(async { Ok(Vec::new()) })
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
