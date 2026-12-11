//! The removed spaces a restore can bring back: the part of a removal
//! record other subsystems read, which `shoal-spaces` writes beside the
//! rest of the record it keeps itself.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use crate::Key;
use crate::kinds::{Index, OnRemove, Reference};
use crate::repositories::RepositoryKind;

crate::stored_record! {
    /// A removed space whose removal record a restore can open until it
    /// expires, which goes with its repository.
    pub RemovedSpaceKind(RemovedSpaceRow) kind removed_spaces {
        const REFERENCES: &'static [Reference<RemovedSpaceRow>] = &[REPOSITORY];
        const INDEXES: &'static [Index<RemovedSpaceRow>] = &[BY_REPOSITORY];

        fn key(removed: &RemovedSpaceRow) -> Key {
            Key::new(removed.space_id.as_str())
        }

        fn space(removed: &RemovedSpaceRow) -> Option<SpaceId> {
            Some(removed.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = pub RemovedSpaceWriter;
    samples = tests::rows();
}

/// A removed space goes with its repository.
const REPOSITORY: Reference<RemovedSpaceRow> = Reference::kind::<RepositoryKind>(
    "repository",
    |removed| (removed.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// The removed spaces of each repository.
pub const BY_REPOSITORY: Index<RemovedSpaceRow> = Index {
    name: "by_repository",
    key: |removed| (removed.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// A removed space as its record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovedSpaceRow {
    pub space_id: SpaceId,
    /// Greater for a record recorded later, which a restore lists first.
    pub sequence: i64,
    /// None for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    /// When its record goes, and with it what it kept.
    pub expires_at: UnixTime,
}

/// The removal record of the space `id`, expired or not.
pub fn removed<'a>(state: &'a crate::State, id: &SpaceId) -> Option<&'a RemovedSpaceRow> {
    state.get::<RemovedSpaceKind>(&Key::new(id.as_str()))
}

/// Whether the space `id` has a removal record, expired or not.
pub fn is_removed(state: &crate::State, id: &SpaceId) -> bool {
    removed(state, id).is_some()
}

/// The removal records of the spaces of the repository `id`.
pub fn of_repository<'a>(state: &'a crate::State, id: &RepositoryId) -> Vec<&'a RemovedSpaceRow> {
    let key = Key::new(id.as_str());
    state
        .find::<RemovedSpaceKind>(&BY_REPOSITORY, &key)
        .collect()
}

/// Every removal record, expired or not.
pub fn all(state: &crate::State) -> impl Iterator<Item = &RemovedSpaceRow> + use<'_> {
    state.all::<RemovedSpaceKind>()
}

#[cfg(test)]
mod tests;
