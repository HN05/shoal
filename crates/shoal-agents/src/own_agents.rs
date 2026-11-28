//! Which spaces have an agent of their own, by the one rule
//! `docs/design/spaces.md` states.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::OwnAgents;

use crate::Agents;
use crate::execution::recovery;

impl Agents {
    /// The spaces with an agent of their own: one that runs, is recorded,
    /// waits in the agent queue or is saved for `shoal resume`.
    pub async fn own_agents(&self) -> Result<OwnAgents> {
        let running = self.running_agent_workspaces().await;
        let mut waiting = self.recorded_agent_spaces().await?;
        waiting.extend(self.queued_agent_workspaces().await?);
        waiting.extend(self.saved_agent_spaces()?);
        Ok(OwnAgents::new(running, waiting))
    }

    /// The spaces a stop saved an agent of, as [`Self::has_saved_agent`]
    /// reads each.
    fn saved_agent_spaces(&self) -> Result<HashSet<SpaceId>> {
        let spaces = recovery::spaces_with_state(&self.paths)?;
        Ok(spaces
            .into_iter()
            .filter(|id| self.has_saved_agent(id))
            .collect())
    }
}
