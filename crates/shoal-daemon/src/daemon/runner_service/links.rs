//! The activity of the items spaces follow, which the runner adds to.

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_runner::daemon::Links;

use crate::daemon::Manager;

impl Links for Manager {
    fn queue_rerun<'a>(
        &'a self,
        id: &'a SpaceId,
        followed: String,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.queue_rerun(self, id, followed, message))
    }
}
