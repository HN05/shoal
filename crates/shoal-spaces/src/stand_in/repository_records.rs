//! The records of the repositories a test registers.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;
use shoal_store::Write;

use crate::daemon::RepositoryRecords;
use crate::stand_in::Recorded;

/// The repositories a test registers.
impl RepositoryRecords for Recorded {
    fn all(&self, db: &Connection) -> Result<Vec<Repository>> {
        super::recorded::registered(db)
    }

    fn touch_repository(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        RepositoryRecords::touch_repository(&Absent, tx, id)
    }
}

/// The repositories a test registers, which keep the time they were
/// registered at as their last use.
pub(crate) struct Untouched(pub(crate) Recorded);

impl RepositoryRecords for Untouched {
    fn all(&self, db: &Connection) -> Result<Vec<Repository>> {
        RepositoryRecords::all(&self.0, db)
    }

    fn touch_repository(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }
}
