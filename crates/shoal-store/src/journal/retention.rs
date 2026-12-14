use crate::{Key, State, Write};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

crate::stored_record! {
    pub(crate) RetentionKind(Deletion) kind journal_retention {
        fn key(deletion: &Deletion) -> Key {
            Key::new(deletion.space_id.as_str())
        }

        fn space(deletion: &Deletion) -> Option<SpaceId> {
            Some(deletion.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = RetentionWriter;
    samples = tests::deletions();
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Deletion {
    pub space_id: SpaceId,
    pub repository_id: Option<RepositoryId>,
    pub removed_at: UnixTime,
}

pub fn record(tx: &Write<'_>, deletion: Deletion) {
    tx.put(&RetentionWriter::new(), deletion);
}

pub(super) fn clear(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&RetentionWriter::new(), &Key::new(id.as_str()));
}

pub(crate) fn deletions(state: &State) -> impl Iterator<Item = &Deletion> {
    state.all::<RetentionKind>()
}

pub fn deletion<'a>(state: &'a State, id: &SpaceId) -> Option<&'a Deletion> {
    state.get::<RetentionKind>(&Key::new(id.as_str()))
}

#[cfg(test)]
mod tests;
