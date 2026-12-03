//! The preparation of migration 430: the identity of the directory each
//! interrupted workspace removal recorded moves from the spaces schema's
//! `removal_directories` into the workspace's record. Core migrates before
//! that schema drops the table, and a retried removal needs the identity
//! to prove what Git left is the workspace's.
use anyhow::Result;
use rusqlite::Connection;

pub(super) fn carry(db: &Connection) -> Result<()> {
    let present: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='removal_directories')",
        [],
        |row| row.get(0),
    )?;
    if present {
        db.execute(
            "UPDATE workspaces
                SET record=json_set(record,'$.removal_directory',removal_directories.identity)
                FROM removal_directories
                WHERE removal_directories.workspace_id=workspaces.id",
            [],
        )?;
    }
    Ok(())
}
