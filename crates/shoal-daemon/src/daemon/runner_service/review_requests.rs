//! The review requests a continuing trigger makes of the reviewers it
//! started.
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::Launch;
use shoal_runner::daemon::ReviewRequests;

use crate::daemon::Manager;

impl ReviewRequests for Manager {
    fn request_review(self: Arc<Self>, launch: Launch) -> BoxFuture<'static, Result<SpaceId>> {
        Box::pin(async move {
            let daemon = self.daemon();
            (self.spaces).request_trigger_review(&daemon, launch).await
        })
    }
}
