//! Which spaces have an agent of their own, by the one rule
//! `docs/design/spaces.md` states, and which of those can still report.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::OwnAgents;

use crate::{Agents, turn_state};

impl Agents {
    /// The spaces with an agent of their own: one that runs, is recorded,
    /// waits in the agent queue or is saved for `shoal resume`. An agent
    /// Shoal did not launch runs while it reports its turn state, and a
    /// chat's agent runs in the workspace it became until it is handed over
    /// there, while the daemon may not list it.
    pub async fn own_agents(&self) -> Result<OwnAgents> {
        let records = self.records.clone();
        let mut running = (self.store)
            .read(move |db| {
                let mut running = turn_state::reported_untracked(db)?;
                running.extend(records.spaces().converting_to_workspaces(db)?);
                Ok(running)
            })
            .await?;
        running.extend(self.running_agent_workspaces().await);
        let mut waiting = self.recorded_agent_spaces().await?;
        waiting.extend(self.queued_agent_workspaces().await?);
        waiting.extend(self.saved_agent_spaces().await?);
        Ok(OwnAgents::new(running, waiting))
    }

    /// The spaces whose agent can still report on its own: one that runs,
    /// including one Shoal did not launch that reports its turn state, one
    /// whose execution is recorded, or one that waits in the agent queue.
    /// An agent saved for `shoal resume` and a failed launch report nothing
    /// until someone acts.
    pub async fn working_agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        let mut working = (self.store)
            .read(|db| turn_state::reported_untracked(db))
            .await?;
        working.extend(self.running_agent_workspaces().await);
        working.extend(self.recorded_agent_spaces().await?);
        working.extend(self.admissible_agent_workspaces().await?);
        Ok(working)
    }

    /// The spaces a stop saved an agent of: one a wrapper waits to restore,
    /// stopped work or a last session, which `shoal resume` restores.
    async fn saved_agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        let saved = self
            .store
            .read(|db| crate::saved_agents::rows::by_space(db))
            .await?;
        Ok(saved.into_keys().collect())
    }
}
