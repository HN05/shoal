//! Core keeps them since the journal and the tree's walks read them.
use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::events::{AgentStateEvent, SpaceEvent};
use shoal_protocol::state::AgentState;

use crate::executions::RecordedExecutionKind;
use crate::kinds::{Index, OnRemove, Reference};
use crate::watches::{Interest, Route};
use crate::{Key, State};

crate::stored_record! {
    pub AgentStateKind(StoredAgentState) kind space_agent_state {
        const REFERENCES: &'static [Reference<StoredAgentState>] = &[SPACE, EXECUTION];
        const INDEXES: &'static [Index<StoredAgentState>] = &[BY_EXECUTION];

        fn key(reported: &StoredAgentState) -> Key {
            Key::new(reported.space_id.as_str())
        }

        fn space(reported: &StoredAgentState) -> Option<SpaceId> {
            Some(reported.space_id.clone())
        }

        fn change_event(
            old: Option<&StoredAgentState>,
            new: &StoredAgentState,
        ) -> Option<(SpaceId, SpaceEvent)> {
            let changed = old.is_none_or(|old| old.state != new.state);
            changed.then(|| (new.space_id.clone(), event(Some(new.state))))
        }

        fn removal_event(reported: &StoredAgentState) -> Option<(SpaceId, SpaceEvent)> {
            Some((reported.space_id.clone(), event(None)))
        }
    }
    schema = crate::CORE;
    writer = pub AgentStateWriter;
    samples = tests::samples();
}

const SPACE: Reference<StoredAgentState> = Reference::kind::<crate::space_records::SpaceKind>(
    "space",
    |reported| Some(Key::new(reported.space_id.as_str())),
    OnRemove::Cascade,
);

const EXECUTION: Reference<StoredAgentState> = Reference::kind::<RecordedExecutionKind>(
    "execution",
    |reported| (reported.execution_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

const BY_EXECUTION: Index<StoredAgentState> = Index {
    name: "by_execution",
    key: |reported| (reported.execution_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// None for an agent Shoal did not launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredAgentState {
    pub space_id: SpaceId,
    pub state: AgentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_id: Option<ExecutionId>,
}

fn event(state: Option<AgentState>) -> SpaceEvent {
    SpaceEvent::AgentState {
        agent_state: AgentStateEvent { state },
    }
}

pub fn get<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredAgentState> {
    state.get::<AgentStateKind>(&Key::new(id.as_str()))
}

pub fn of_execution<'s>(state: &'s State, id: &ExecutionId) -> Option<&'s StoredAgentState> {
    let mut reported = state.find::<AgentStateKind>(&BY_EXECUTION, &Key::new(id.as_str()));
    reported.next()
}

struct ReportingExecution;

impl Route for ReportingExecution {
    type Source = RecordedExecutionKind;
    type Target = AgentStateKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let connected = |state: &State| {
            state
                .get::<RecordedExecutionKind>(key)
                .is_some_and(|execution| execution.state.connected())
        };
        if connected(before) == connected(after) {
            return Vec::new();
        }
        [before, after]
            .into_iter()
            .flat_map(|state| state.find::<AgentStateKind>(&BY_EXECUTION, key))
            .map(|reported| Key::new(reported.space_id.as_str()))
            .collect()
    }
}

pub fn reporting_execution(id: &SpaceId) -> Interest {
    Interest::one::<ReportingExecution>(Key::new(id.as_str()))
}

pub fn all(state: &State) -> impl Iterator<Item = &StoredAgentState> {
    state.all::<AgentStateKind>()
}

/// Counts as an agent of the space whether or not the daemon tracks it.
pub fn reporting_spaces(state: &State) -> HashSet<SpaceId> {
    all(state)
        .map(|reported| reported.space_id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
