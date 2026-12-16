//! What the daemon knows of a space's agent: running, queued, or stopped
//! with a session to restore.
use anyhow::Result;
use shoal_agents::saved_agents::rows as saved_agents;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::subscriptions::records::{ActivityState, AgentActivity};
use shoal_store::State;

use crate::{
    daemon::store::{self, AgentExecution},
    model::Space,
    state::{AgentState, ExecutionState, QueueState},
};

/// The agent of `space` as `state` records it: running or unconfirmed,
/// else one reporting its turns untracked, else queued, else stopped with
/// a session to restore or a wrapper waiting to restore it.
pub(super) fn activity(state: &State, space: &Space) -> Result<Option<AgentActivity>> {
    let execution = store::executions::agent_execution(state, &space.id);
    if let Some(execution) = (execution.as_ref())
        .filter(|execution| execution.started || execution.state == ExecutionState::Unknown)
    {
        return Ok(Some(running(state, execution, space)));
    }
    // An agent started from an exported workspace environment reports its
    // turns without a tracked execution.
    if let (None, Some(status)) = (&execution, space.agent_state) {
        let (turn, thread) = work(state, space);
        return Ok(Some(AgentActivity {
            state: activity_of(status.state),
            agent: None,
            since: Some(status.since),
            turn,
            thread,
        }));
    }
    if let Some(entry) = shoal_agents::queue::entries::first_of_space(state, &space.id)? {
        return Ok(Some(AgentActivity {
            state: match entry.state {
                QueueState::Queued => ActivityState::Queued,
                QueueState::Starting => ActivityState::Starting,
                QueueState::Failed => ActivityState::Failed,
            },
            agent: Some(entry.agent.clone()),
            since: Some(entry.created_at),
            turn: None,
            thread: None,
        }));
    }
    let saved = saved_agents::of_space(state, &space.id);
    let stopped = saved.iter().find_map(|entry| entry.agent().cloned());
    Ok(
        (stopped.or(execution.map(|execution| execution.agent))).map(|agent| AgentActivity {
            state: ActivityState::Stopped,
            agent: Some(agent),
            since: None,
            turn: None,
            thread: None,
        }),
    )
}

/// The agent `execution` runs, or may still run after a restart.
fn running(records: &State, execution: &AgentExecution, space: &Space) -> AgentActivity {
    let (state, since) = match (execution.state, space.agent_state) {
        (ExecutionState::Unknown, _) => (ActivityState::Unconfirmed, None),
        (_, Some(status)) => (activity_of(status.state), Some(status.since)),
        (_, None) => (ActivityState::Running, None),
    };
    let (turn, thread) = work(records, space);
    AgentActivity {
        state,
        agent: Some(execution.agent.clone()),
        since,
        turn,
        thread,
    }
}

/// The turn the running agent of `space` is in and the thread it works for.
fn work(state: &State, space: &Space) -> (Option<i64>, Option<ItemNumber>) {
    let (turn, _) = shoal_agents::turn_state::turn_of(state, &space.id);
    let thread = shoal_coordination::edits::records::current_thread(state, &space.id)
        .and_then(|id| shoal_coordination::threads::number_of(state, id).ok());
    (turn, thread)
}

fn activity_of(state: AgentState) -> ActivityState {
    match state {
        AgentState::Working => ActivityState::Working,
        AgentState::Waiting => ActivityState::Waiting,
        AgentState::Idle => ActivityState::Idle,
    }
}
