use std::path::Path;

use anyhow::Result;
use shoal_store::Write;

use crate::daemon::AlertRecords;

pub(super) struct NoAttachments;

impl AlertRecords for NoAttachments {
    fn rebase_attachments(&self, _: &Write<'_>, _: &Path, _: &Path) -> Result<()> {
        Ok(())
    }
}
