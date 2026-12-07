use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// The space a move left here below another, which goes with either.
    pub(crate) MovedKind(MovedParent) kind moved_parents {
        const REFERENCES: &'static [Reference<MovedParent>] = &[
            Reference::table(
                "space",
                ("spaces", "id"),
                |moved| Some(Key::new(moved.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::table(
                "parent",
                ("spaces", "id"),
                |moved| Some(Key::new(moved.parent_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<MovedParent>] = &[BY_PARENT];

        fn key(moved: &MovedParent) -> Key {
            Key::new(moved.space_id.as_str())
        }

        fn space(moved: &MovedParent) -> Option<SpaceId> {
            Some(moved.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = MovedWriter;
    samples = tests::moved();
}

/// The spaces left below each space.
const BY_PARENT: Index<MovedParent> = Index {
    name: "by_parent",
    key: |moved| Some(Key::new(moved.parent_id.as_str())),
};

/// A space a move left here, with the space it was below.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MovedParent {
    space_id: SpaceId,
    parent_id: SpaceId,
}

/// Record that the space `space` was below `parent`, replacing what an
/// earlier move recorded.
pub(crate) fn record(tx: &Write<'_>, space: &SpaceId, parent: &SpaceId) {
    let moved = MovedParent {
        space_id: space.clone(),
        parent_id: parent.clone(),
    };
    tx.put(&MovedWriter::new(), moved);
}

/// Forget what a move recorded of the space `space`.
pub(crate) fn forget(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&MovedWriter::new(), &Key::new(space.as_str()));
}

/// The spaces a move left below the space `parent`.
pub(super) fn below(state: &State, parent: &SpaceId) -> Vec<SpaceId> {
    let key = Key::new(parent.as_str());
    let below = state.find::<MovedKind>(&BY_PARENT, &key);
    below.map(|moved| moved.space_id.clone()).collect()
}

/// Each space a move left here, with the space it was below.
pub(super) fn all(state: &State) -> Vec<(SpaceId, SpaceId)> {
    (state.all::<MovedKind>())
        .map(|moved| (moved.space_id.clone(), moved.parent_id.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
