use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::{Key, State, Write};
use std::collections::HashSet;

use crate::space_operations::SpaceOperations;

shoal_store::stored_record! {
    pub(crate) TakenKind(Taken) kind moving_spaces {
        const REFERENCES: &'static [Reference<Taken>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |taken| Some(Key::new(taken.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<SpaceOperations>(
                "operation",
                |taken| Some(operation_kinds::key(taken.operation_id)),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<Taken>] = &[BY_SPACE, BY_OPERATION];

        fn key(taken: &Taken) -> Key {
            key(&taken.space_id, taken.operation_id)
        }

        fn space(taken: &Taken) -> Option<SpaceId> {
            Some(taken.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = TakenWriter;
    samples = tests::taken();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Taken {
    space_id: SpaceId,
    operation_id: OperationId,
}

const BY_SPACE: Index<Taken> = Index {
    name: "by_space",
    key: |taken| Some(Key::new(taken.space_id.as_str())),
};

const BY_OPERATION: Index<Taken> = Index {
    name: "by_operation",
    key: |taken| Some(operation_kinds::key(taken.operation_id)),
};

fn key(space: &SpaceId, operation: OperationId) -> Key {
    Key::of(&[space.as_str(), operation_kinds::key(operation).as_str()])
}

pub(super) fn take(tx: &Write<'_>, space: &SpaceId, operation: OperationId) {
    let (space_id, operation_id) = (space.clone(), operation);
    tx.put(
        &TakenWriter::new(),
        Taken {
            space_id,
            operation_id,
        },
    );
}

/// The move's removal cascades to these records only once the transaction
/// commits.
pub(super) fn release(tx: &Write<'_>, operation: OperationId) {
    let state = tx.state();
    let index = operation_kinds::key(operation);
    for taken in state.find::<TakenKind>(&BY_OPERATION, &index) {
        tx.remove(&TakenWriter::new(), &key(&taken.space_id, operation));
    }
}

pub(crate) fn moves_of(state: &State, id: &SpaceId) -> Vec<OperationId> {
    let index = Key::new(id.as_str());
    (state.find::<TakenKind>(&BY_SPACE, &index))
        .map(|taken| taken.operation_id)
        .collect()
}

pub fn moving_spaces(state: &State) -> HashSet<SpaceId> {
    (state.all::<TakenKind>())
        .map(|taken| taken.space_id.clone())
        .collect()
}

pub fn moving(state: &State, id: &SpaceId) -> bool {
    !moves_of(state, id).is_empty()
}

/// The package of a moving space carries the threads numbered in it, which
/// would lose a change made meanwhile.
pub fn ensure_threads_stay(state: &State, id: &SpaceId) -> anyhow::Result<()> {
    ensure_staying(state, id, "threads")
}

/// The same for the files attached to it.
pub(crate) fn ensure_files_stay(state: &State, id: &SpaceId) -> anyhow::Result<()> {
    ensure_staying(state, id, "attached files")
}

fn ensure_staying(state: &State, id: &SpaceId, carried: &str) -> anyhow::Result<()> {
    if !moving(state, id) {
        return Ok(());
    }
    let space = shoal_store::spaces::shown(state, id);
    let message = format!(
        "space {space} is moving to another machine with its {carried}. Retry once the move ends"
    );
    Err(crate::refusal::Refusal::new(crate::refusal::Reason::MoveInProgress, message).into())
}

#[cfg(test)]
mod tests;
