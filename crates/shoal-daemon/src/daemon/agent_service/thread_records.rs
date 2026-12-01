//! The threads spaces open.
use shoal_agents::daemon::ThreadRecords;

use super::AgentRecords;
use crate::daemon::threads;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;

impl ThreadRecords for AgentRecords {
    fn waits_for_holder(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        Ok(threads::waiting_count(db, id)? > 0)
    }
}
