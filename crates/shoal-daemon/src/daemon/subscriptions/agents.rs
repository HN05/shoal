//! What the daemon knows of spaces' agents: running, queued, or stopped
//! with a session to restore.
use shoal_ids::space_ids::SpaceId;
use std::collections::HashMap;

use anyhow::Result;

use crate::{
    daemon::{
        Manager,
        store::{self, AgentExecution},
    },
    model::{QueueEntry, Space},
    state::{AgentState, ExecutionState, QueueState},
};
use shoal_agents::saved_agents::rows as saved_agents;
use shoal_protocol::subscriptions::records::{ActivityState, AgentActivity};

/// What the daemon knows of the agents of every space.
pub(super) struct Agents {
    /// The agent execution saying most about each space's agent, by space
    /// ID.
    executions: HashMap<SpaceId, AgentExecution>,
    /// Queued launches and restores, by the space they start in.
    queued: HashMap<SpaceId, QueueEntry>,
    /// The first stopped agent with a session to restore, by space ID.
    stopped: HashMap<SpaceId, crate::agent::Agent>,
}

impl Agents {
    /// The space's agent: running or unconfirmed, else one reporting its
    /// turns untracked, else queued, else stopped with a session to restore
    /// or a wrapper waiting to restore it.
    pub(super) fn activity(&self, space: &Space) -> Option<AgentActivity> {
        let execution = self.executions.get(&space.id);
        if let Some(execution) = execution
            .filter(|execution| execution.started || execution.state == ExecutionState::Unknown)
        {
            return Some(running(execution, space));
        }
        // An agent started from an exported workspace environment reports
        // its turns without a tracked execution.
        if let (None, Some(status)) = (execution, space.agent_state) {
            return Some(AgentActivity {
                state: turn(status.state),
                agent: None,
                since: Some(status.since),
            });
        }
        if let Some(entry) = self.queued.get(&space.id) {
            return Some(AgentActivity {
                state: match entry.state {
                    QueueState::Queued => ActivityState::Queued,
                    QueueState::Starting => ActivityState::Starting,
                    QueueState::Failed => ActivityState::Failed,
                },
                agent: Some(entry.agent.clone()),
                since: Some(entry.created_at),
            });
        }
        let stopped = self.stopped.get(&space.id);
        stopped
            .or(execution.map(|execution| &execution.agent))
            .map(|agent| AgentActivity {
                state: ActivityState::Stopped,
                agent: Some(agent.clone()),
                since: None,
            })
    }
}

/// The agent `execution` runs, or may still run after a restart.
fn running(execution: &AgentExecution, space: &Space) -> AgentActivity {
    let (state, since) = match (execution.state, space.agent_state) {
        (ExecutionState::Unknown, _) => (ActivityState::Unconfirmed, None),
        (_, Some(status)) => (turn(status.state), Some(status.since)),
        (_, None) => (ActivityState::Running, None),
    };
    AgentActivity {
        state,
        agent: Some(execution.agent.clone()),
        since,
    }
}

fn turn(state: AgentState) -> ActivityState {
    match state {
        AgentState::Working => ActivityState::Working,
        AgentState::Waiting => ActivityState::Waiting,
        AgentState::Idle => ActivityState::Idle,
    }
}

/// The running, queued and stopped agents of `spaces`.
pub(super) async fn load(manager: &Manager) -> Result<Agents> {
    Ok(Agents {
        executions: manager.store.read(|db| store::agent_executions(db)).await?,
        queued: queued(manager).await?,
        stopped: stopped(manager).await?,
    })
}

/// The first queued launch or restore of each space.
async fn queued(manager: &Manager) -> Result<HashMap<SpaceId, QueueEntry>> {
    let mut queued = HashMap::new();
    for entry in manager.agents.queue_entries(manager).await? {
        if let Some(space) = entry.space() {
            queued.entry(space.to_owned()).or_insert(entry);
        }
    }
    Ok(queued)
}

/// The agent each space can resume: its first stopped agent, which
/// protection or a restart stopped, or else its first last session, which a
/// normal stop or exit keeps.
async fn stopped(manager: &Manager) -> Result<HashMap<SpaceId, crate::agent::Agent>> {
    let saved = (manager.store)
        .read(|db| Ok(saved_agents::by_space(db.state())))
        .await?;
    Ok((saved.into_iter())
        .filter_map(|(space, saved)| {
            Some((
                space,
                saved.iter().find_map(|entry| entry.agent().cloned())?,
            ))
        })
        .collect())
}
