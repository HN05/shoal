use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::EditRecords;

impl EditRecords for Recorded {
    fn end_commands(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }
}
