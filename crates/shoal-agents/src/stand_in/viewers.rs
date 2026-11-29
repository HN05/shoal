//! The viewers of demos' simulators, none of which runs.
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;

use super::Recorded;
use crate::daemon::Viewers;

impl Viewers for Recorded {
    fn retire_execution_viewer<'a>(&'a self, _: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn viewer_spawn_lock(&self, _: &ExecutionId) -> Arc<tokio::sync::Mutex<()>> {
        Arc::default()
    }

    fn viewer_group<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<Option<u32>>> {
        Absent.viewer_group(execution)
    }

    fn end_viewer(&self, _: &ExecutionId) {}
}
