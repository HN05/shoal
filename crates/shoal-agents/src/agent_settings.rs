//! The agent tiers and switch a space has of its own, over its mode's, which
//! `shoal start` and `shoal set` give it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfSpace};

shoal_store::stored_record! {
    /// A space's own agent settings, which go with the space.
    pub(crate) SettingsKind(StoredSettings) kind space_agent_settings {
        const REFERENCES: &'static [Reference<StoredSettings>] = &[kind_references::space()];

        fn key(settings: &StoredSettings) -> Key {
            Key::new(settings.space_id.as_str())
        }

        fn space(settings: &StoredSettings) -> Option<SpaceId> {
            Some(settings.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SettingsWriter;
    samples = shoal_protocol::test_support::agent_tiers::settings()
        .into_iter()
        .enumerate()
        .map(|(at, settings)| StoredSettings {
            space_id: SpaceId::from(format!("space-{at}")),
            settings,
        })
        .collect();
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSettings {
    space_id: SpaceId,
    #[serde(flatten)]
    settings: SpaceAgentSettings,
}

impl OfSpace for StoredSettings {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// The agent settings the space `id` has of its own.
pub fn get(state: &State, id: &SpaceId) -> SpaceAgentSettings {
    let stored = state.get::<SettingsKind>(&Key::new(id.as_str()));
    stored
        .map(|stored| stored.settings.clone())
        .unwrap_or_default()
}

/// Apply `change` to the agent settings of the space `id`.
pub fn change(tx: &Write<'_>, id: &SpaceId, change: &AgentSettingsChange) {
    let settings = change.applied(get(&tx.state(), id));
    if settings.is_empty() {
        tx.remove(&SettingsWriter::new(), &Key::new(id.as_str()));
        return;
    }
    let space_id = id.clone();
    tx.put(
        &SettingsWriter::new(),
        StoredSettings { space_id, settings },
    );
}
