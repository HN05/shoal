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
    /// A space a recorded move takes, whose agents stay stopped here until
    /// the move ends, which goes with the space and with the move.
    pub(crate) TakenKind(Taken) kind moving_spaces {
        const REFERENCES: &'static [Reference<Taken>] = &[
            Reference::table(
                "space",
                ("spaces", "id"),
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

/// Record that the move `operation` takes the space `space`.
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

/// Forget the spaces the move `operation` takes, as it ends. Its removal
/// cascades to them only once the transaction commits.
pub(super) fn release(tx: &Write<'_>, operation: OperationId) {
    let state = tx.state();
    let index = operation_kinds::key(operation);
    for taken in state.find::<TakenKind>(&BY_OPERATION, &index) {
        tx.remove(&TakenWriter::new(), &key(&taken.space_id, operation));
    }
}

/// The moves that take the space `id`.
pub(crate) fn moves_of(state: &State, id: &SpaceId) -> Vec<OperationId> {
    let index = Key::new(id.as_str());
    (state.find::<TakenKind>(&BY_SPACE, &index))
        .map(|taken| taken.operation_id)
        .collect()
}

/// Every space a recorded move takes.
pub fn moving_spaces(state: &State) -> HashSet<SpaceId> {
    (state.all::<TakenKind>())
        .map(|taken| taken.space_id.clone())
        .collect()
}

/// Whether a recorded move takes the space `id`, as the moved space or
/// one it carries.
pub fn moving(state: &State, id: &SpaceId) -> bool {
    !moves_of(state, id).is_empty()
}

#[cfg(test)]
mod tests;
