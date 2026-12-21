use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use crate::kinds::{Index, OnRemove, Reference};
use crate::{Key, State};

crate::stored_record! {
    pub TurnRetryKind(StoredTurnRetry) kind space_turn_retries {
        const REFERENCES: &'static [Reference<StoredTurnRetry>] = &[SPACE];
        const INDEXES: &'static [Index<StoredTurnRetry>] = &[BY_EXECUTION];

        fn key(retry: &StoredTurnRetry) -> Key {
            Key::new(retry.space_id.as_str())
        }

        fn space(retry: &StoredTurnRetry) -> Option<SpaceId> {
            Some(retry.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = pub TurnRetryWriter;
    samples = vec![
        StoredTurnRetry {
            space_id: "waiting".into(),
            execution_id: "run-0".into(),
            delivered: false,
        },
        StoredTurnRetry {
            space_id: "delivered".into(),
            execution_id: "run-1".into(),
            delivered: true,
        },
    ];
}

const SPACE: Reference<StoredTurnRetry> = Reference::kind::<crate::space_records::SpaceKind>(
    "space",
    |retry| Some(Key::new(retry.space_id.as_str())),
    OnRemove::Cascade,
);

const BY_EXECUTION: Index<StoredTurnRetry> = Index {
    name: "by_execution",
    key: |retry| Some(Key::new(retry.execution_id.as_str())),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredTurnRetry {
    pub space_id: SpaceId,
    pub execution_id: ExecutionId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delivered: bool,
}

pub fn get<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredTurnRetry> {
    state.get::<TurnRetryKind>(&Key::new(id.as_str()))
}

pub fn of_execution<'s>(
    state: &'s State,
    id: &ExecutionId,
) -> impl Iterator<Item = &'s StoredTurnRetry> {
    state.find::<TurnRetryKind>(&BY_EXECUTION, &Key::new(id.as_str()))
}

pub fn all(state: &State) -> impl Iterator<Item = &StoredTurnRetry> {
    state.all::<TurnRetryKind>()
}
