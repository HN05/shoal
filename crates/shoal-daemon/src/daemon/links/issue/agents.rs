use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_links::daemon::SpaceAgent;
use shoal_store::State;

use crate::daemon::{Manager, agent_queue};

struct AgentRecord {
    done: bool,
    present: bool,
}

impl Manager {
    pub(in crate::daemon::links) async fn issue_agent(&self, id: &SpaceId) -> Result<SpaceAgent> {
        let state = self.store.state();
        let (record, sleeps) = (agent_record(&state, id)?, agent_sleeps(&state, id));
        Ok(SpaceAgent {
            done: record.done,
            present: record.present || sleeps,
        })
    }
}

fn agent_sleeps(state: &State, id: &SpaceId) -> bool {
    !shoal_agents::saved_agents::rows::restore_requests(state, id).is_empty()
}

fn agent_record(state: &State, id: &SpaceId) -> Result<AgentRecord> {
    let recorded = recorded_outside_queue(state, id)?;
    Ok(AgentRecord {
        done: recorded.done,
        present: recorded.present || agent_queue::store::queues_agent_of(state, id),
    })
}

fn recorded_outside_queue(state: &State, id: &SpaceId) -> Result<AgentRecord> {
    let done = shoal_spaces::spaces::done::is_done(state, id);
    let runs = (crate::daemon::store::executions(state, id)?.iter())
        .any(|execution| execution.agent.is_some());
    Ok(AgentRecord {
        done,
        present: runs || shoal_spaces::conversions::pending::conversion(state, id)?.is_some(),
    })
}

#[cfg(test)]
mod tests;
