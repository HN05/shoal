//! The last check of each workspace against its default conflict target,
//! which merging reads instead of checking again.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::model::{ChangedOnBothSides, ConflictCheck};

shoal_store::stored_record! {
    /// A workspace's last check against its default conflict target, as its
    /// row keeps it.
    CheckRecord(StoredCheck) in changed_on_both_sides.record;
    schema = crate::SCHEMA;
    samples = tests::checks();
}

/// What a check's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredCheck {
    target: String,
    target_commit: CommitId,
    head: CommitId,
    /// The files changed on both sides, empty when the check found none.
    files: Vec<String>,
}

impl From<StoredCheck> for ChangedOnBothSides {
    fn from(stored: StoredCheck) -> Self {
        let StoredCheck {
            target,
            target_commit,
            head,
            files,
        } = stored;
        Self {
            target,
            target_commit,
            head,
            files,
        }
    }
}

/// Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, check: &ConflictCheck) -> Result<()> {
    let stored = StoredCheck {
        target: check.target.clone(),
        target_commit: check.target_commit.clone(),
        head: check.head.clone(),
        files: check.changed_on_both_sides.clone(),
    };
    db.execute(
        "INSERT OR REPLACE INTO changed_on_both_sides(workspace_id,record)
            SELECT ?1,?2 WHERE EXISTS (SELECT 1 FROM workspaces WHERE id=?1)",
        params![check.workspace_id, Json::<CheckRecord>::new(stored)],
    )?;
    Ok(())
}

pub fn get(db: &Connection, workspace_id: &SpaceId) -> Result<Option<ChangedOnBothSides>> {
    let found = db
        .query_row(
            "SELECT workspace_id,record FROM changed_on_both_sides WHERE workspace_id=?1",
            [workspace_id],
            checked,
        )
        .optional()?;
    Ok(found.map(|(_, check)| check))
}

/// The checks that found files changed on both sides, by workspace ID.
pub fn listing_files(db: &Connection) -> Result<Vec<(SpaceId, ChangedOnBothSides)>> {
    let mut statement =
        db.prepare("SELECT workspace_id,record FROM changed_on_both_sides ORDER BY workspace_id")?;
    let rows = statement.query_map([], checked)?;
    Ok(finding_files(rows.collect::<rusqlite::Result<_>>()?))
}

/// Of `checks`, those that found files changed on both sides.
fn finding_files(checks: Vec<(SpaceId, ChangedOnBothSides)>) -> Vec<(SpaceId, ChangedOnBothSides)> {
    (checks.into_iter())
        .filter(|(_, check)| !check.files.is_empty())
        .collect()
}

/// The workspace and the check its row keeps.
fn checked(row: &rusqlite::Row<'_>) -> rusqlite::Result<(SpaceId, ChangedOnBothSides)> {
    let check = row.get::<_, Json<CheckRecord>>("record")?.into_inner();
    Ok((row.get("workspace_id")?, check.into()))
}

#[cfg(test)]
mod tests;
