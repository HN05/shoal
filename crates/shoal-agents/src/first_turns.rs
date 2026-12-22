//! Which spaces' agents have taken no turn. `docs/design/coordination.md`
//! says how a message reaches such an agent.
use crate::kind_references::{self, OfSpace};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::NewSession;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::{Agents, state::AgentState};

shoal_store::stored_record! {
    /// A space whose agent opened its session at an empty prompt the
    /// wrapper prompts and has started no turn since, which goes with the
    /// space.
    pub(crate) EmptyPromptKind(StoredEmptyPrompt) kind empty_prompts {
        const REFERENCES: &'static [Reference<StoredEmptyPrompt>] = &[kind_references::space()];

        fn key(stored: &StoredEmptyPrompt) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredEmptyPrompt) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = EmptyPromptWriter;
    samples = vec![StoredEmptyPrompt { space_id: SpaceId::from("space-0") }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredEmptyPrompt {
    space_id: SpaceId,
}

impl OfSpace for StoredEmptyPrompt {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// Whether the agent of the space `id` opened its session at an empty
/// prompt and has started no turn since, so no hook of its runs until a
/// prompt starts its first turn.
pub fn at_empty_prompt(state: &State, id: &SpaceId) -> bool {
    state
        .get::<EmptyPromptKind>(&Key::new(id.as_str()))
        .is_some()
}

/// Record how the agent of the space `id` opened the new session it began.
pub(crate) fn opened(tx: &Write<'_>, id: &SpaceId, opened: NewSession) {
    let writer = EmptyPromptWriter::new();
    match opened {
        NewSession::Unprompted => {
            let space_id = id.clone();
            tx.put(&writer, StoredEmptyPrompt { space_id });
        }
        NewSession::Prompted | NewSession::AwaitsUser => {
            tx.remove(&writer, &Key::new(id.as_str()));
        }
    }
}

/// Forget that the agent of the space `id` waits at an empty prompt once it
/// reports `state` working, which starts its first turn.
pub(crate) fn follow_state(tx: &Write<'_>, id: &SpaceId, state: AgentState) {
    if state == AgentState::Working {
        tx.remove(&EmptyPromptWriter::new(), &Key::new(id.as_str()));
    }
}

impl Agents {
    /// [`at_empty_prompt`] for the agent of the space `id`.
    pub fn waits_at_empty_prompt(&self, id: &SpaceId) -> bool {
        at_empty_prompt(&self.store.state(), id)
    }
}

#[cfg(test)]
mod tests;
