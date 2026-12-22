//! The agent tiers and switch a space has of its own, which the agents'
//! records keep, as `shoal set`, removal and restore read and give them.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};

use crate::Spaces;

impl Spaces {
    /// The agent settings the space `id` has of its own.
    pub fn own_agent_settings(&self, id: &SpaceId) -> SpaceAgentSettings {
        (self.records.agent_settings()).of_space(&self.store.state(), id)
    }

    /// Give the space `id` back the agent settings `own` it had of its own.
    pub async fn give_agent_settings(&self, id: &SpaceId, own: &SpaceAgentSettings) -> Result<()> {
        if own.is_empty() {
            return Ok(());
        }
        let (id, records) = (id.clone(), self.records.clone());
        let change = AgentSettingsChange::Set(own.clone());
        self.store
            .write(move |db| {
                records.agent_settings().change(db, &id, &change);
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod tests;
