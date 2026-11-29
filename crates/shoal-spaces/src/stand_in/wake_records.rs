//! The records of agents' wakes, for the tests that set none.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TurnRetry;
use shoal_store::Write;

use crate::daemon::WakeRecords;

/// Agents that Shoal set no wake for.
pub(crate) struct Unscheduled;

impl WakeRecords for Unscheduled {
    fn cancel_wake(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn turn_retry(&self, _: &Connection, _: &SpaceId) -> Result<Option<TurnRetry>> {
        Ok(Default::default())
    }
}
