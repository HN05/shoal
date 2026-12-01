//! The rows of the checkpoints table: a checkpoint's columns, and the
//! record of the fields no query reads.
use anyhow::Result;
use rusqlite::{Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::model::{Checkpoint, CheckpointCause};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A checkpoint, as its row keeps it.
    pub(crate) CheckpointRecord(StoredCheckpoint) in checkpoints.record;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// What a checkpoint's record holds: each field no column of its row holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCheckpoint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    cause: CheckpointCause,
    branch: Option<BranchName>,
    head: CommitId,
    commit: CommitId,
    files_omitted: bool,
    created_at: UnixTime,
}

/// Where a checkpoint belongs and when it expires, which the columns of the
/// rows that keep it hold.
pub(crate) struct CheckpointKey {
    pub workspace_id: SpaceId,
    pub repository_id: RepositoryId,
    pub number: CheckpointNumber,
    pub expires_at: UnixTime,
}

impl StoredCheckpoint {
    /// The record of `checkpoint`, and the key its columns keep.
    pub(crate) fn split(checkpoint: &Checkpoint) -> (Self, CheckpointKey) {
        let Checkpoint {
            workspace_id,
            repository_id,
            number,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        } = checkpoint.clone();
        let record = Self {
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
        };
        let key = CheckpointKey {
            workspace_id,
            repository_id,
            number,
            expires_at,
        };
        (record, key)
    }

    /// The checkpoint this record keeps under `key`.
    pub(crate) fn checkpoint(self, key: CheckpointKey) -> Checkpoint {
        let Self {
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
        } = self;
        let CheckpointKey {
            workspace_id,
            repository_id,
            number,
            expires_at,
        } = key;
        Checkpoint {
            workspace_id,
            repository_id,
            number,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        }
    }
}

/// The columns of a checkpoint's row.
const COLUMNS: [&str; 5] = [
    "workspace_id",
    "number",
    "repository_id",
    "expires_at",
    "record",
];

/// What a query selects to read checkpoints of the table `alias`.
pub(crate) fn columns(alias: &str) -> String {
    let columns = COLUMNS.map(|column| format!("{alias}.{column}"));
    columns.join(",")
}

pub(crate) fn insert(db: &Write<'_>, checkpoint: &Checkpoint) -> Result<()> {
    let (record, key) = StoredCheckpoint::split(checkpoint);
    db.execute(
        "INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
            VALUES (?1,?2,?3,?4,?5)",
        params![
            key.workspace_id,
            key.number,
            key.repository_id,
            key.expires_at,
            Json::<CheckpointRecord>::new(record),
        ],
    )?;
    Ok(())
}

/// Reads the columns [`columns`] selects.
pub(crate) fn checkpoint(row: &Row<'_>) -> rusqlite::Result<Checkpoint> {
    let record: Json<CheckpointRecord> = row.get("record")?;
    Ok(record.into_inner().checkpoint(CheckpointKey {
        workspace_id: row.get("workspace_id")?,
        repository_id: row.get("repository_id")?,
        number: row.get("number")?,
        expires_at: row.get("expires_at")?,
    }))
}

#[cfg(test)]
mod tests;
