use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::State;

use crate::daemon::TurnRecords;

pub(crate) struct Idle;

impl TurnRecords for Idle {
    fn agent_turn(&self, _: &State, _: &SpaceId) -> (Option<i64>, Option<ExecutionId>) {
        (None, None)
    }
}
