use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::updates::{SnapshotState, Update};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::kinds::{Index, OnRemove, Reference};

shoal_store::stored_record! {
    pub(crate) CursorKind(StoredCursor) kind pr_activity {
        const REFERENCES: &'static [Reference<StoredCursor>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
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
    pub(crate) PendingKind(StoredPending) kind pending_updates {
        const REFERENCES: &'static [Reference<StoredPending>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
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
    pub(crate) ObservedKind(StoredObserved) kind space_item_activity {
        const REFERENCES: &'static [Reference<StoredObserved>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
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

pub(crate) fn key(id: &SpaceId, url: &str) -> Key {
    Key::of(&[id.as_str(), url])
}

pub(crate) const PENDING_BY_SPACE: Index<StoredPending> = Index {
    name: "by_space",
    key: |pending| Some(Key::new(pending.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCursor {
    pub space_id: SpaceId,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SnapshotState>,
    #[serde(flatten)]
    pub record: WatchRecord,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPending {
    pub space_id: SpaceId,
    pub url: String,
    pub updates: Vec<Update>,
}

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
