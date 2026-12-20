//! Which spaces have something to do that a hand-over takes, read one space
//! at a time so that keep-awake can follow a change in one space alone.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::ExecutionState;
use shoal_store::{State, agent_states};

use crate::{
    queue::store::{handover_launches, launch_starts, restore_queued},
    saved_agents,
    state::AgentState,
    turn_state,
};

/// The spaces with something to do, in one snapshot of the store's state, so
/// work that moves from one stage to the next meanwhile shows in one of
/// them. The `open` spaces are this machine's spaces that are not done.
pub(crate) fn spaces_with_work(state: &State, open: &HashSet<SpaceId>) -> Result<HashSet<SpaceId>> {
    let mut spaces = HashSet::new();
    for id in candidates(state, open.iter().cloned()) {
        if has_work(state, &id, open.contains(&id))? {
            spaces.insert(id);
        }
    }
    Ok(spaces)
}

/// The `open` spaces and every space with a turn state, an execution, a
/// queue entry or a run, which [`has_work`] reads.
pub(crate) fn candidates(state: &State, open: impl Iterator<Item = SpaceId>) -> HashSet<SpaceId> {
    let turns = turn_state::all(state).into_iter().map(|(id, _)| id);
    let executions = shoal_store::executions::all(state).into_iter();
    let executions = executions.map(|execution| execution.space_id.clone());
    let entries = shoal_store::agent_queue::all(state).into_iter();
    let entries = entries.filter_map(|entry| entry.space_id.clone());
    let runs = crate::handed_runs::run_spaces(state).cloned();
    (open
        .chain(turns)
        .chain(executions)
        .chain(entries)
        .chain(runs))
    .collect()
}

/// Whether the space `id` has something to do: an agent that works on a
/// turn or starts, a launch that waits in the queue as another machine could
/// queue it, also while its workspace prepares, an agent's restore that a
/// wrapper requested, or that waits in the queue or starts, and a `shoal
/// run` command that waits or runs. A launch waits, and a requested restore
/// counts, only in an `open` space: one of this machine's that is not done,
/// since a done space's launch and restores wait for the user. A space whose
/// launch no package carries stays here with it. A hand-over holds the queue
/// first, so nothing starts meanwhile.
pub(crate) fn has_work(state: &State, id: &SpaceId, open: bool) -> Result<bool> {
    let starting = agent_starts(state, id);
    let launches = handover_launches(state, id)?;
    if launches.held || (launch_starts(state, id) && !starting) {
        return Ok(false);
    }
    let waiting = open && (launches.carried || restore_requested(state, id));
    Ok(works(state, id)
        || starting
        || waiting
        || restore_queued(state, id)
        || crate::handed_runs::has_runs(state, id))
}

fn works(state: &State, id: &SpaceId) -> bool {
    turn_state::get(state, id).is_some_and(|status| status.state == AgentState::Working)
}

/// Whether an agent of the space `id` registered and has yet to start or
/// report its state, as once a launch or a restore the queue admitted
/// registered, whose queue entry is gone by then. An agent whose tool
/// reports no state counts only until it starts.
fn agent_starts(state: &State, id: &SpaceId) -> bool {
    (shoal_store::executions::of_space(state, id).into_iter())
        .filter(|execution| execution.details.agent.is_some())
        .filter(|execution| execution.state == ExecutionState::Running)
        .filter(|execution| execution.details.child.is_none())
        .any(|execution| agent_states::of_execution(state, &execution.id).is_none())
}

/// Whether a wrapper requested a restore of the agent of the space `id`
/// that the queue has yet to take, as once a stop saved it.
fn restore_requested(state: &State, id: &SpaceId) -> bool {
    !saved_agents::rows::restore_requests(state, id).is_empty()
}
