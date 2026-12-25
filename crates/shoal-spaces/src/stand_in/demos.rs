use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::{DemoRecords, Demos};

pub(crate) struct Unrun;

impl Demos for Unrun {
    fn run_stops(&self, _: ForeignFollowUps) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl DemoRecords for Unrun {
    fn plan_stops(&self, _: &Write<'_>, _: &SpaceId) -> Result<ForeignFollowUps> {
        Ok(ForeignFollowUps::new(()))
    }
}

pub(crate) struct Stuck;

impl Demos for Stuck {
    fn run_stops(&self, _: ForeignFollowUps) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { anyhow::bail!("the demo's process did not exit") })
    }
}
