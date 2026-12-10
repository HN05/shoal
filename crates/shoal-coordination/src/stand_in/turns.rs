//! Agents' turns, for the tests that record what a space changes.
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::State;

use crate::daemon::TurnRecords;

/// Agents that are in no turn, as before their first prompt.
pub(crate) struct Idle;

impl TurnRecords for Idle {
    fn agent_turn(&self, _: &State, _: &SpaceId) -> (Option<i64>, Option<ExecutionId>) {
        (None, None)
    }
}
