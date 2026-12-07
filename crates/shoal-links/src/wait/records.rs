//! The records that watch cursors and background polls keep of the items
//! spaces follow, which `shoal-forge` shapes: what a watch or a poll last
//! saw of an item, and the updates a watch delivered that wait for their
//! acknowledgement. Each goes with its space.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::updates::{SnapshotState, Update};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::kinds::{Index, OnRemove, Reference};

shoal_store::stored_record! {
    /// What a space's watch saw of an item, as its cursor keeps it.
    pub(crate) CursorKind(StoredCursor) kind pr_activity {
        const REFERENCES: &'static [Reference<StoredCursor>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |cursor| Some(Key::new(cursor.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(cursor: &StoredCursor) -> Key {
            key(&cursor.space_id, &cursor.url)
        }

        fn space(cursor: &StoredCursor) -> Option<SpaceId> {
            Some(cursor.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = CursorWriter;
    samples = tests::cursors();
}

shoal_store::stored_record! {
    /// The updates a space's watch delivered from an item that wait for
    /// their acknowledgement.
    pub(crate) PendingKind(StoredPending) kind pending_updates {
        const REFERENCES: &'static [Reference<StoredPending>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |pending| Some(Key::new(pending.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredPending>] = &[PENDING_BY_SPACE];

        fn key(pending: &StoredPending) -> Key {
            key(&pending.space_id, &pending.url)
        }

        fn space(pending: &StoredPending) -> Option<SpaceId> {
            Some(pending.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PendingWriter;
    samples = tests::pending();
}

shoal_store::stored_record! {
    /// What the background poll last saw of an item a space follows.
    pub(crate) ObservedKind(StoredObserved) kind space_item_activity {
        const REFERENCES: &'static [Reference<StoredObserved>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |observed| Some(Key::new(observed.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(observed: &StoredObserved) -> Key {
            key(&observed.space_id, &observed.url)
        }

        fn space(observed: &StoredObserved) -> Option<SpaceId> {
            Some(observed.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ObservedWriter;
    samples = tests::observed();
}

/// The key of the record of the item at `url` the space `id` follows.
pub(crate) fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

/// The pending updates of each space.
pub(crate) const PENDING_BY_SPACE: Index<StoredPending> = Index {
    name: "by_space",
    key: |pending| Some(Key::new(pending.space_id.as_str())),
};

/// A watch cursor's record of an item, with the snapshot's state, which
/// the record itself leaves out.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCursor {
    pub space_id: SpaceId,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SnapshotState>,
    #[serde(flatten)]
    pub record: WatchRecord,
}

/// The updates a watch delivered from an item.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPending {
    pub space_id: SpaceId,
    pub url: String,
    pub updates: Vec<Update>,
}

/// The background poll's observation of an item, with the snapshot's
/// state, which the snapshot itself leaves out.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredObserved {
    pub space_id: SpaceId,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SnapshotState>,
    #[serde(flatten)]
    pub snapshot: Snapshot,
}

#[cfg(test)]
mod tests;
