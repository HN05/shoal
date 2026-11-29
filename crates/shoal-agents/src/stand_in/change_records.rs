//! The records of the commands agents run, which the fixture keeps none of.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::ChangeRecords;

impl ChangeRecords for Recorded {
    fn end_commands(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }
}
