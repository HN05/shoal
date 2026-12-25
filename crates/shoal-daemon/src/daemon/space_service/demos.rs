//! The demos the spaces' workspaces run.
use anyhow::{Result, anyhow};
use futures_util::future::BoxFuture;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;

use crate::daemon::Manager;

impl shoal_spaces::daemon::Demos for Manager {
    fn run_stops(&self, planned: ForeignFollowUps) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let planned = (planned.into_inner::<shoal_demos::stops::Planned>())
                .map_err(|other| anyhow!("the demos cannot run {other:?}"))?;
            self.demos.run_stops(self, planned).await
        })
    }
}
