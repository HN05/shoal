//! An agent queue the user sees empty.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::model::QueueEntry;

use crate::daemon::QueueView;

/// Nothing waits in the agent queue.
pub(super) struct EmptyQueue;

impl QueueView for EmptyQueue {
    fn visible_queue(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
