//! `docs/design/coordination.md` says how a message reaches an agent that has
//! taken no turn since it opened a new session or since its restore.
use crate::kind_references::{self, OfSpace};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::executions::NewSession;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::execution::recovery::{LastSessionExt as _, RecordExt as _, SavedValue, resumed_prompt};
use crate::messages::WakingUnread;
use crate::{Agents, daemon::Daemon, state::AgentState, state::QueueState};

shoal_store::stored_record! {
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

shoal_store::stored_record! {
    pub(crate) UnturnedRestoreKind(StoredUnturnedRestore) kind unturned_restores {
        const REFERENCES: &'static [Reference<StoredUnturnedRestore>] =
            &[kind_references::space()];

        fn key(stored: &StoredUnturnedRestore) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredUnturnedRestore) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = UnturnedRestoreWriter;
    samples = vec![StoredUnturnedRestore { space_id: SpaceId::from("space-0"), expected: true }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredUnturnedRestore {
    space_id: SpaceId,
    expected: bool,
}

impl OfSpace for StoredUnturnedRestore {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SinceRestore {
    #[default]
    Turned,
    Idled,
    MissedTurn,
}

pub(crate) fn since_restore(state: &State, id: &SpaceId) -> SinceRestore {
    match state.get::<UnturnedRestoreKind>(&Key::new(id.as_str())) {
        None => SinceRestore::Turned,
        Some(restore) if restore.expected => SinceRestore::MissedTurn,
        Some(_) => SinceRestore::Idled,
    }
}

/// Forgets it, so a message to the stopped agent does not count as its first
/// turn's.
pub(crate) fn take_since_restore(tx: &Write<'_>, id: &SpaceId) -> SinceRestore {
    let since = since_restore(&tx.state(), id);
    tx.remove(&UnturnedRestoreWriter::new(), &Key::new(id.as_str()));
    since
}

/// A restore Shoal queued on its own waits for its update instead.
fn resumes_unturned(state: &State, id: &SpaceId) -> bool {
    let resuming = crate::queue::store::restores_in(state, id)
        .any(|queued| !queued.restore.automatic || queued.state == QueueState::Starting);
    resuming
        || (since_restore(state, id) != SinceRestore::Turned
            && shoal_store::executions::agent_execution(state, id).is_some())
}

/// What people and agents sent the agent meanwhile starts its turn, since no
/// activity of its own would carry it.
pub(crate) fn restoring(tx: &Write<'_>, id: &SpaceId, execution: &ExecutionId, due: bool) {
    crate::messages::wake_for_sent(tx, id);
    let state = tx.state();
    let expected = due
        || told_to_continue(&state, execution)
        || crate::messages::waking_unread(&state, id) != WakingUnread::Nothing;
    let space_id = id.clone();
    tx.put(
        &UnturnedRestoreWriter::new(),
        StoredUnturnedRestore { space_id, expected },
    );
}

fn told_to_continue(state: &State, execution: &ExecutionId) -> bool {
    let saved = crate::saved_agents::rows::of_execution(state, execution);
    let session = match saved.map(|(_, entry)| entry.value) {
        Some(SavedValue::Stopped(record)) => record.into_last_session(execution.clone(), None),
        Some(SavedValue::LastSession(session)) => *session,
        Some(SavedValue::Command(_)) | None => return false,
    };
    match session.starts_fresh() {
        true => session.ending().prompt.is_some(),
        false => resumed_prompt(session.ending(), None).is_some(),
    }
}

/// No hook of such an agent runs until a prompt starts its first turn.
pub fn at_empty_prompt(state: &State, id: &SpaceId) -> bool {
    state
        .get::<EmptyPromptKind>(&Key::new(id.as_str()))
        .is_some()
}

/// An agent that reported nothing yet waits for its first turn when it opened
/// at an empty prompt or came back with nothing to do.
pub(crate) fn between_turns(state: &State, id: &SpaceId) -> bool {
    match crate::turn_state::current(state, id) {
        Some(status) => status.state == AgentState::Idle,
        None => at_empty_prompt(state, id) || since_restore(state, id) == SinceRestore::Idled,
    }
}

pub(crate) fn opened(tx: &Write<'_>, id: &SpaceId, opened: NewSession) {
    tx.remove(&UnturnedRestoreWriter::new(), &Key::new(id.as_str()));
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

pub(crate) fn follow_state(tx: &Write<'_>, id: &SpaceId, state: AgentState) {
    if state == AgentState::Working {
        let key = Key::new(id.as_str());
        tx.remove(&EmptyPromptWriter::new(), &key);
        tx.remove(&UnturnedRestoreWriter::new(), &key);
    }
}

impl Agents {
    pub async fn takes_first_turn(&self, daemon: &dyn Daemon, id: &SpaceId) -> bool {
        let queued = {
            let state = self.store.state();
            if at_empty_prompt(&state, id) || resumes_unturned(&state, id) {
                return true;
            }
            crate::queue::store::launching_agent_in(&state, id)
        };
        let Some(agent) = queued else {
            return false;
        };
        let Ok(space) = daemon.spaces().space_by_id(id).await else {
            return false;
        };
        let settings = daemon.settings().space_settings(&space).await;
        settings.is_ok_and(|settings| crate::agents::takes_waiting_alerts_first(&settings, &agent))
    }

    pub fn waits_at_empty_prompt(&self, id: &SpaceId) -> bool {
        at_empty_prompt(&self.store.state(), id)
    }
}

#[cfg(test)]
mod tests;
