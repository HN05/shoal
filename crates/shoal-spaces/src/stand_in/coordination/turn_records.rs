use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

pub(crate) struct Idle;

impl shoal_coordination::daemon::TurnRecords for Idle {
    fn agent_turn(&self, _: &State, _: &SpaceId) -> (Option<i64>, Option<ExecutionId>) {
        (None, None)
    }
}
