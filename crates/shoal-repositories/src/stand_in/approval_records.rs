//! No approval request.
use std::path::Path;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{State, Write};

use crate::daemon::ApprovalRecords;

/// No request is active, and no proposal keeps a file.
pub(super) struct NoRequests;

impl ApprovalRecords for NoRequests {
    fn requests_in(&self, _: &State, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn rebase_proposal_files(&self, _: &Write<'_>, _: &Path, _: &Path) -> Result<()> {
        Ok(())
    }
}
