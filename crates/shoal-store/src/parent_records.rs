//! The record of each parent link in `space_parents`: what it keeps of a
//! parent another joined machine runs, which this machine has no row for.
//! `shoal-spaces` writes it, and the journal names such a parent by it.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{RefWorktree, SpaceRef};
use shoal_protocol::space_names::SpaceName;

use crate::records::Json;

crate::stored_record! {
    /// What a parent link keeps beside the two spaces it links.
    pub ParentRecord(StoredParent) in space_parents.record;
    samples = tests::parents();
}

/// What a parent link's record holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredParent {
    /// A parent another joined machine runs, as the hub listed it when the
    /// link was made; none for a parent here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<ListedParent>,
}

/// A parent on another machine, by the name and worktree the hub lists it
/// with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedParent {
    pub name: SpaceName,
    /// None for a chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<RefWorktree>,
}

impl ListedParent {
    pub fn of(listed: &SpaceRef) -> Self {
        Self {
            name: listed.name.clone(),
            worktree: listed.worktree.clone(),
        }
    }

    /// The parent `id` as a record names another space.
    pub fn space_ref(self, id: SpaceId) -> SpaceRef {
        SpaceRef {
            id,
            name: self.name,
            worktree: self.worktree,
        }
    }
}

/// The link of the space `id` to a parent other than space 0: the parent's
/// ID and the link's record.
pub fn link(db: &Connection, id: &SpaceId) -> Result<Option<(SpaceId, StoredParent)>> {
    Ok(db
        .query_row(
            "SELECT parent_id,record FROM space_parents WHERE space_id=?1 AND parent_id<>?2",
            [id, &SpaceId::root()],
            |row| {
                let record: Json<ParentRecord> = row.get(1)?;
                Ok((row.get(0)?, record.into_inner()))
            },
        )
        .optional()?)
}

/// The parent `id` that a space's `link` names: the space here, else the
/// one another joined machine runs, as the link keeps it.
pub fn parent_ref(db: &Connection, id: SpaceId, link: StoredParent) -> Result<Option<SpaceRef>> {
    Ok(match crate::tree::space_ref_of(db, &id)? {
        Some(here) => Some(here),
        None => (link.elsewhere).map(|listed| listed.space_ref(id)),
    })
}

/// The parent of the space `id` as its link names it; none for a space
/// below space 0.
pub fn named_parent(db: &Connection, id: &SpaceId) -> Result<Option<SpaceRef>> {
    match link(db, id)? {
        Some((parent, link)) => parent_ref(db, parent, link),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
