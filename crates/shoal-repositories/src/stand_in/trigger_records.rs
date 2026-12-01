//! No trigger state of a repository.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;

use crate::daemon::TriggerRecords;

/// No trigger of the repository keeps runtime state.
pub(super) struct NoTriggers;

impl TriggerRecords for NoTriggers {
    fn forget_repository_triggers(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }
}
