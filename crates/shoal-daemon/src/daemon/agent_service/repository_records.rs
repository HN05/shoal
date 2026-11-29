//! The registered repositories.
use shoal_agents::daemon::RepositoryRecords;

use super::AgentRecords;
use crate::daemon::store;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;

impl RepositoryRecords for AgentRecords {
    fn repository_registered(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        store::exists(db, "SELECT 1 FROM repositories WHERE id=?1", [id])
    }
}
