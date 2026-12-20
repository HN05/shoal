use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::pool::{CarriedLogin, PooledTask};
use shoal_store::Write;

use crate::daemon::{LeftPool, LinkRecords};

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
