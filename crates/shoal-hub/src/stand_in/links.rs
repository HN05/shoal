use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::pool::{CarriedLogin, PooledTask};
use shoal_store::Write;

use crate::daemon::{LeftPool, LinkRecords, Links};

pub(super) struct FollowsNothing;

impl Links for FollowsNothing {
    fn awaiting_activity(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async { Ok(HashSet::new()) })
    }
}

pub(crate) struct NoPooledIssues;

impl LinkRecords for NoPooledIssues {
    fn pool_issues(&self, _: &Write<'_>, _: &PooledTask) -> Result<()> {
        Ok(())
    }

    fn grant_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<Vec<CarriedLogin>> {
        Ok(Vec::new())
    }

    fn hand_over_issues(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn release_issues(&self, _: &Write<'_>, _: &PooledTask) -> Result<Option<LeftPool>> {
        Ok(None)
    }
}
