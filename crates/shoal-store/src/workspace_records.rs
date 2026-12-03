//! The record of each workspace's row: what Shoal keeps of a workspace
//! beside the columns SQL keys, checks or indexes. `shoal-spaces` writes
//! it, and the store's shared reads read it too.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::BranchName;

use crate::records::Json;

crate::stored_record! {
    /// What a workspace's row keeps beside its columns.
    pub WorkspaceRecord(StoredWorkspace) in workspaces.record;
    samples = tests::workspaces();
}

/// What a workspace's record holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredWorkspace {
    /// Why its last lifecycle move failed, such as its setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The branch its worktree had checked out when Shoal last looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_branch: Option<BranchName>,
    /// How many times its lifecycle state has changed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lifecycle_generation: i64,
    /// When the workspace was last active, from which cleanup counts its
    /// idle time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<UnixTime>,
    /// What the workspace was copied from, when it is a copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<StoredCopy>,
    /// The identity of its worktree's directory, recorded before Git began
    /// deleting it, which proves what Git leaves there the workspace's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_directory: Option<String>,
}

/// What a copy started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredCopy {
    /// The workspace it copies.
    pub from: SpaceId,
    /// The checkpoint of that workspace it copies; none for its live files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    /// Its own checkpoint of the files it started with.
    pub starting_checkpoint: CheckpointNumber,
    /// The tree of the index it started with.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub index: String,
}

fn is_zero(generation: &i64) -> bool {
    *generation == 0
}

/// The record of the workspace `id`, none for no workspace.
pub fn stored(db: &Connection, id: &SpaceId) -> Result<Option<StoredWorkspace>> {
    let record: Option<Json<WorkspaceRecord>> = db
        .query_row("SELECT record FROM workspaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(record.map(Json::into_inner))
}

#[cfg(test)]
mod tests;
