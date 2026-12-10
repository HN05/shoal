//! What the spaces read of the executions recorded in them.
use std::collections::HashSet;

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::State;
use shoal_store::executions::{self, RecordedExecution};

use crate::{agent::Agent, state::ExecutionState};

/// The executions of the space, those in `state` only when given.
pub fn execution_count(store: &State, space_id: &SpaceId, state: Option<ExecutionState>) -> usize {
    (executions::of_space(store, space_id).iter())
        .filter(|execution| state.is_none_or(|state| execution.state == state))
        .count()
}

pub fn execution_state(state: &State, id: &ExecutionId) -> Option<(SpaceId, ExecutionState)> {
    executions::get(state, id).map(|execution| (execution.space_id.clone(), execution.state))
}

pub fn newest_execution(state: &State, space_id: &SpaceId) -> Option<ExecutionId> {
    newest_first(state, space_id)
        .next()
        .map(|execution| execution.id.clone())
}

/// The agent of the newest execution of the space that runs one.
pub fn newest_agent(state: &State, space_id: &SpaceId) -> Option<Agent> {
    newest_first(state, space_id).find_map(|execution| execution.details.agent.clone())
}

fn newest_first<'s>(
    state: &'s State,
    space_id: &SpaceId,
) -> impl Iterator<Item = &'s RecordedExecution> {
    executions::of_space(state, space_id).into_iter().rev()
}

pub fn spaces_with_executions(state: &State) -> HashSet<SpaceId> {
    (executions::all(state).into_iter())
        .map(|execution| execution.space_id.clone())
        .collect()
}
