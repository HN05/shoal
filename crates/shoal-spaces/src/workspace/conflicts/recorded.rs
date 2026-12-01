//! The last check of each workspace against its default conflict target,
//! which merging reads instead of checking again.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::model::{ChangedOnBothSides, ConflictCheck};

shoal_store::stored_record! {
    /// The files a check found changed on both sides, as its row keeps them.
    ChangedFilesRecord(Vec<String>) in changed_on_both_sides.files;
    schema = crate::SCHEMA;
    samples = vec![vec!["Cargo.lock".into(), "migrations/0042_users.sql".into()], Vec::new()];
}

/// Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, check: &ConflictCheck) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO changed_on_both_sides(workspace_id,target,target_commit,head,files)
            SELECT ?1,?2,?3,?4,?5 WHERE EXISTS (SELECT 1 FROM workspaces WHERE id=?1)",
        params![
            check.workspace_id,
            check.target,
            check.target_commit,
            check.head,
            Json::<ChangedFilesRecord>::new(check.changed_on_both_sides.clone()),
        ],
    )?;
    Ok(())
}

pub fn get(db: &Connection, workspace_id: &SpaceId) -> Result<Option<ChangedOnBothSides>> {
    let found = db
        .query_row(
            &format!("SELECT {COLUMNS} FROM changed_on_both_sides WHERE workspace_id=?1"),
            [workspace_id],
            checked,
        )
        .optional()?;
    Ok(found.map(|(_, check)| check))
}

/// By workspace ID.
pub fn listing_files(db: &Connection) -> Result<Vec<(SpaceId, ChangedOnBothSides)>> {
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS} FROM changed_on_both_sides WHERE files != '[]'"
    ))?;
    let rows = statement.query_map([], checked)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

const COLUMNS: &str = "workspace_id,target,target_commit,head,files";

/// The workspace and check the columns [`COLUMNS`] names keep.
fn checked(row: &rusqlite::Row<'_>) -> rusqlite::Result<(SpaceId, ChangedOnBothSides)> {
    let files: Json<ChangedFilesRecord> = row.get("files")?;
    let check = ChangedOnBothSides {
        target: row.get("target")?,
        target_commit: row.get("target_commit")?,
        head: row.get("head")?,
        files: files.into_inner(),
    };
    Ok((row.get("workspace_id")?, check))
}
