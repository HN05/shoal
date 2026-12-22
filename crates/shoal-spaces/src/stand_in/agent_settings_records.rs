//! The agent settings each space has of its own, which the stand-in keeps
//! in memory.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_store::{State, Write};

use super::recorded::Recorded;
use crate::daemon::AgentSettingsRecords;

pub(crate) struct Kept(pub(crate) Recorded);

impl AgentSettingsRecords for Kept {
    fn of_space(&self, _: &State, id: &SpaceId) -> SpaceAgentSettings {
        let kept = self.0.agent_settings.lock().unwrap();
        kept.get(id).cloned().unwrap_or_default()
    }

    fn change(&self, _: &Write<'_>, id: &SpaceId, change: &AgentSettingsChange) {
        let mut kept = self.0.agent_settings.lock().unwrap();
        let settings = change.applied(kept.remove(id).unwrap_or_default());
        if !settings.is_empty() {
            kept.insert(id.clone(), settings);
        }
    }
}
