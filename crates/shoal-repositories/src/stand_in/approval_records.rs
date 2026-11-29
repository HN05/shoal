//! No approval request.
use std::path::Path;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;

use crate::daemon::ApprovalRecords;

/// No request is active, and no proposal keeps a file.
pub(super) struct NoRequests;

impl ApprovalRecords for NoRequests {
    fn requests_in(&self, _: &Connection, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn rebase_proposal_files(&self, _: &Write<'_>, _: &Path, _: &Path) -> Result<()> {
        Ok(())
    }
}
