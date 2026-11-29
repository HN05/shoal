//! The preparations of workspaces that wait for what clears.
use crate::daemon::Manager;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Preparations;
use std::sync::Arc;

impl Preparations for Manager {
    fn start_waiting_preparations(self: Arc<Self>) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move {
            let daemon = self.daemon();
            self.spaces.start_waiting_preparations(&daemon).await
        })
    }
}
