//! The records of reviews, for the tests that review nothing.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::Write;

use crate::daemon::ReviewRecords;

/// Workspaces that no review covers or requires.
pub(crate) struct Unreviewed;

impl ReviewRecords for Unreviewed {
    fn latest_review(
        &self,
        _: &Read<'_>,
        _: &SpaceId,
    ) -> Result<Option<shoal_protocol::reviews::ReviewStatus>> {
        Ok(None)
    }

    fn drop_pending_reviews(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn cancel_pending_reviews_of(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }
}
