//! The sessions that fresh restarts left behind. No agent goes on from one, so
//! the space lists them only for their transcripts.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::transcripts::ReportedSession;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfSpace};

/// An agent that clears its context every hour leaves this many in four days.
const KEPT: usize = 100;

shoal_store::stored_record! {
    pub(crate) ClearedKind(StoredCleared) kind cleared_sessions {
        const REFERENCES: &'static [Reference<StoredCleared>] = &[kind_references::space()];
        const INDEXES: &'static [Index<StoredCleared>] = &[BY_SPACE];

        fn key(cleared: &StoredCleared) -> Key {
            Key::new(cleared.execution_id.as_str())
        }

        fn space(cleared: &StoredCleared) -> Option<SpaceId> {
            Some(cleared.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ClearedWriter;
    samples = vec![StoredCleared {
        execution_id: "execution".into(),
        space_id: "space".into(),
        agent: Agent::from("claude"),
        session: "session".into(),
        number: 1,
    }];
}

const BY_SPACE: Index<StoredCleared> = Index {
    name: "by_space",
    key: |cleared| Some(Key::new(cleared.space_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCleared {
    execution_id: ExecutionId,
    space_id: SpaceId,
    agent: Agent,
    session: AgentSessionId,
    /// Counts up within the space, since restarts may share a second.
    number: u64,
}

impl OfSpace for StoredCleared {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// The newest first.
fn of_space_records<'s>(state: &'s State, space: &SpaceId) -> Vec<&'s StoredCleared> {
    let mut cleared: Vec<_> = state
        .find::<ClearedKind>(&BY_SPACE, &Key::new(space.as_str()))
        .collect();
    cleared.sort_by_key(|cleared| std::cmp::Reverse(cleared.number));
    cleared
}

pub(super) fn record(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    agent: &Agent,
    session: AgentSessionId,
) {
    let state = tx.state();
    let key = Key::new(execution.as_str());
    if state.get::<ClearedKind>(&key).is_some() {
        return;
    }
    let earlier = of_space_records(&state, space);
    let number = (earlier.first()).map_or(1, |newest| newest.number + 1);
    for dropped in earlier.into_iter().skip(KEPT - 1) {
        let key = Key::new(dropped.execution_id.as_str());
        tx.remove(&ClearedWriter::new(), &key);
    }
    let cleared = StoredCleared {
        execution_id: execution.clone(),
        space_id: space.clone(),
        agent: agent.clone(),
        session,
        number,
    };
    tx.put(&ClearedWriter::new(), cleared);
}

pub fn of_space(state: &State, space: &SpaceId) -> Vec<ReportedSession> {
    (of_space_records(state, space).into_iter())
        .map(|cleared| ReportedSession {
            agent: cleared.agent.clone(),
            session: cleared.session.clone(),
            execution: Some(cleared.execution_id.clone()),
            current: false,
            continued_from: None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
