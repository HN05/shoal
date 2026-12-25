use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_tiers::{AgentSettingsChange, SpaceAgentSettings};
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfSpace};

shoal_store::stored_record! {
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

pub fn get(state: &State, id: &SpaceId) -> SpaceAgentSettings {
    let stored = state.get::<SettingsKind>(&Key::new(id.as_str()));
    stored
        .map(|stored| stored.settings.clone())
        .unwrap_or_default()
}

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
