//! The viewers of the simulators demos run.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Viewers;
use shoal_ids::execution_ids::ExecutionId;
use std::sync::Arc;

impl Viewers for Manager {
    fn viewer_group<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<Option<u32>>> {
        Box::pin(async {
            let viewer = self.demos.running_viewer(execution).await?;
            Ok(viewer.map(|viewer| viewer.process.pid))
        })
    }

    fn retire_execution_viewer<'a>(
        &'a self,
        execution: &'a ExecutionId,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.demos.retire_execution_viewer(execution))
    }

    fn viewer_spawn_lock(&self, execution: &ExecutionId) -> Arc<tokio::sync::Mutex<()>> {
        self.demos.viewer_spawn_lock(execution)
    }

    fn end_viewer(&self, execution: &ExecutionId) {
        self.demos.end_viewer(execution);
    }
}
