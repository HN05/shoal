//! The threads spaces open.
use shoal_agents::daemon::ThreadRecords;

use super::AgentRecords;
use crate::daemon::threads;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;

impl ThreadRecords for AgentRecords {
    fn waits_for_holder(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool> {
        Ok(threads::waiting_count(read, id)? > 0)
    }
}
