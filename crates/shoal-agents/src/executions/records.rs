//! The records of executions, which shoal-agents alone writes: each
//! changes by reading its record, changing it and writing it back in one
//! transaction.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::executions::{self, RecordedExecution};
use shoal_store::transitions::Transition;
use shoal_store::{ExecutionWriter, Key, State, StoredExecution, Write, kind_ids};

use crate::state::ExecutionState;

/// Record the running execution `id` of the space `space_id`, keeping
/// `details`, after the executions recorded before it.
pub fn insert(tx: &Write<'_>, (id, space_id): (&ExecutionId, &SpaceId), details: StoredExecution) {
    let writer = ExecutionWriter::new();
    let execution = RecordedExecution {
        id: id.clone(),
        space_id: space_id.clone(),
        state: ExecutionState::Running,
        number: kind_ids::next(tx, &writer),
        details,
    };
    tx.put(&writer, execution);
}

/// What the execution `id` keeps beside its space and state, while it
/// exists.
pub fn get(state: &State, id: &ExecutionId) -> Option<StoredExecution> {
    executions::get(state, id).map(|execution| execution.details.clone())
}

/// Change the record of the execution `id` as `change` does, while it
/// exists. Whether it exists.
pub fn update(tx: &Write<'_>, id: &ExecutionId, change: impl FnOnce(&mut StoredExecution)) -> bool {
    let Some(mut execution) = executions::get(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut execution.details);
    tx.put(&ExecutionWriter::new(), execution);
    true
}

/// Move the execution `id` to `to` while it is in one of `from`.
pub fn transition(
    tx: &Write<'_>,
    id: &ExecutionId,
    from: &[ExecutionState],
    to: ExecutionState,
) -> Transition<ExecutionState> {
    let Some(execution) = executions::get(&tx.state(), id).cloned() else {
        return Transition::Gone;
    };
    if !from.contains(&execution.state) {
        return Transition::Stale(execution.state);
    }
    tx.put(
        &ExecutionWriter::new(),
        RecordedExecution {
            state: to,
            ..execution
        },
    );
    Transition::Moved
}

/// Forget the execution `id` while it is in `state`, or in any state for
/// none. Whether it was recorded so.
pub fn remove(tx: &Write<'_>, id: &ExecutionId, state: Option<ExecutionState>) -> bool {
    let recorded = executions::get(&tx.state(), id)
        .is_some_and(|execution| state.is_none_or(|state| execution.state == state));
    if recorded {
        tx.remove(&ExecutionWriter::new(), &Key::new(id.as_str()));
    }
    recorded
}

/// The state of the execution `id`; none once it is forgotten.
pub fn state(state: &State, id: &ExecutionId) -> Option<ExecutionState> {
    executions::get(state, id).map(|execution| execution.state)
}

/// The executions in a connected state.
pub fn connected(state: &State) -> Vec<ExecutionId> {
    (executions::all(state).into_iter())
        .filter(|execution| execution.state.connected())
        .map(|execution| execution.id.clone())
        .collect()
}
