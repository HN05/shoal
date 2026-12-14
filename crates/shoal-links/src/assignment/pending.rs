use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Key, State, Write,
    kinds::{Index, OnRemove, Reference},
};

use crate::wait::records::key;

shoal_store::stored_record! {
    pub(crate) PendingAssignments(PendingAssignment) kind pending_assignments {
        const REFERENCES: &'static [Reference<PendingAssignment>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |pending| Some(Key::new(pending.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<PendingAssignment>] = &[BY_SPACE];

        fn key(pending: &PendingAssignment) -> Key {
            key(&pending.space_id, pending.item.url())
        }

        fn space(pending: &PendingAssignment) -> Option<SpaceId> {
            Some(pending.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PendingWriter;
    samples = tests::assignments();
}

const BY_SPACE: Index<PendingAssignment> = Index {
    name: "by_space",
    key: |pending| Some(Key::new(pending.space_id.as_str())),
};

#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct PendingAssignment {
    space_id: SpaceId,
    item: ItemRef,
}

pub(super) fn record(tx: &Write<'_>, id: &SpaceId, item: &ItemRef) {
    tx.put(
        &PendingWriter::new(),
        PendingAssignment {
            space_id: id.clone(),
            item: item.clone(),
        },
    );
}

pub(crate) fn forget(tx: &Write<'_>, id: &SpaceId, url: &str) -> bool {
    tx.remove(&PendingWriter::new(), &key(id, url))
}

pub(crate) fn items(state: &State, id: &SpaceId) -> Vec<ItemRef> {
    state
        .find::<PendingAssignments>(&BY_SPACE, &Key::new(id.as_str()))
        .map(|pending| pending.item.clone())
        .collect()
}

#[cfg(test)]
mod tests;
