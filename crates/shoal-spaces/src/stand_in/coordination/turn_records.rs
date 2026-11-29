//! Agents' turns as coordination reads them, for the tests that record
//! what a space changes.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

/// Agents that are in no turn, as before their first prompt.
pub(crate) struct Idle;

impl shoal_coordination::daemon::TurnRecords for Idle {
    fn agent_turn(
        &self,
        _: &Connection,
        _: &SpaceId,
    ) -> Result<(Option<i64>, Option<ExecutionId>)> {
        Ok((None, None))
    }
}
