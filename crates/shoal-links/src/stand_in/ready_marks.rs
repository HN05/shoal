//! Ready marks, for the tests that unlink items.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::ReadyMarkRecords;

/// Spaces that hold no ready marks, as before any `shoal ready`.
pub struct Unmarked;

impl ReadyMarkRecords for Unmarked {
    fn forget_ready_marks(&self, _: &Write<'_>, _: &SpaceId, _: &[String]) -> Result<()> {
        Ok(())
    }
}
