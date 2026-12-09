//! The records of the repositories a test registers.
use std::path::PathBuf;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::{State, Write};

use crate::daemon::RepositoryRecords;
use crate::stand_in::Recorded;

/// The repositories a test registers.
impl RepositoryRecords for Recorded {
    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        RepositoryRecords::touch_repository(&Absent, tx, id)
    }

    /// No test of the subsystem moves a repository.
    fn move_destinations(&self, _: &State) -> Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }
}

/// The repositories a test registers, which keep the time they were
/// registered at as their last use.
pub(crate) struct Untouched(pub(crate) Recorded);

impl RepositoryRecords for Untouched {
    fn touch_repository(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn move_destinations(&self, state: &State) -> Result<Vec<PathBuf>> {
        RepositoryRecords::move_destinations(&self.0, state)
    }
}
