use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::ReadyMarkRecords;

pub struct Unmarked;

impl ReadyMarkRecords for Unmarked {
    fn forget_ready_marks(&self, _: &Write<'_>, _: &SpaceId, _: &[String]) -> Result<()> {
        Ok(())
    }
}
