use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, tree::OwnAgents};

use crate::{Agents, turn_state};

impl Agents {
    /// An agent Shoal did not launch runs while it reports its turn state, and
    /// a chat's agent runs in the workspace it became until it is handed over
    /// there, while the daemon may not list it.
    pub async fn own_agents(&self) -> Result<OwnAgents> {
        let connected = self.running_agent_workspaces().await;
        let state = self.store.state();
        let mut running = turn_state::reported_untracked(&state);
        running.extend(self.records.spaces().converting_to_workspaces(&state));
        running.extend(connected);
        let mut waiting = recorded_and_queued(&state);
        waiting.extend(crate::saved_agents::rows::by_space(&state).into_keys());
        Ok(OwnAgents::new(running, waiting))
    }

    /// An agent saved for `shoal resume` and a failed launch report nothing
    /// until someone acts.
    pub async fn working_agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        let connected = self.running_agent_workspaces().await;
        let state = self.store.state();
        let mut working = turn_state::reported_untracked(&state);
        working.extend(connected);
        working.extend(recorded_and_queued(&state));
        Ok(working)
    }
}

fn recorded_and_queued(state: &State) -> HashSet<SpaceId> {
    let mut spaces = crate::queue::entries::queued_agent_workspaces(state);
    spaces.extend(shoal_store::agent_executions(state).into_keys());
    spaces
}
