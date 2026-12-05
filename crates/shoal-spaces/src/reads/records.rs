//! The rows of `space_reads`, each a space that reads a workspace's
//! worktree.
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{
    follow_ups::{FollowUp, FollowUps},
    model::{ReadWorktree, SpaceRef},
    notifications::AlertKind,
};

/// `reader` reads the worktree of the workspace `read`, which it may do
/// already.
pub fn record(tx: &Write<'_>, reader: &SpaceId, read: &SpaceId) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO space_reads(reader_id,read_id) VALUES (?1,?2)",
        [reader, read],
    )?;
    Ok(())
}

/// `reader` no longer reads the worktree of `read`.
pub fn forget(tx: &Write<'_>, reader: &SpaceId, read: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM space_reads WHERE reader_id=?1 AND read_id=?2",
        [reader, read],
    )?;
    Ok(())
}

/// The worktrees `reader` reads, by name.
pub fn of(db: &Connection, reader: &SpaceId) -> Result<Vec<ReadWorktree>> {
    let mut read = db
        .prepare_cached(
            "SELECT spaces.id,spaces.number,spaces.record,workspaces.path FROM space_reads
                JOIN spaces ON spaces.id=space_reads.read_id
                JOIN workspaces ON workspaces.id=space_reads.read_id
             WHERE space_reads.reader_id=?1",
        )?
        .query_map([reader], |row| {
            Ok(ReadWorktree {
                id: row.get("id")?,
                number: row.get("number")?,
                name: shoal_store::space_records::name(row, "record")?,
                path: row.get::<_, String>("path")?.into(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    read.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(read)
}

/// The spaces that read the worktree of `read`, by name.
pub fn readers(db: &Connection, read: &SpaceId) -> Result<Vec<SpaceRef>> {
    let readers = db
        .prepare_cached(
            "SELECT spaces.id,spaces.record AS space_record,workspaces.id IS NOT NULL,
                workspaces.branch
             FROM space_reads JOIN spaces ON spaces.id=space_reads.reader_id
                LEFT JOIN workspaces ON workspaces.id=spaces.id
             WHERE space_reads.read_id=?1",
        )?
        .query_map([read], shoal_store::tree::space_ref)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(crate::tree::by_name(readers))
}

/// The spaces whose worktrees `reader` reads.
pub fn read_ids(db: &Connection, reader: &SpaceId) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare_cached("SELECT read_id FROM space_reads WHERE reader_id=?1")?
        .query_map([reader], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The space `read` loses its worktree here, by its removal, conversion or
/// move, which ends every reading of it. Returns what tells each reader.
pub fn end(tx: &Write<'_>, read: &SpaceId) -> Result<FollowUps> {
    let shown = crate::store::spaces::shown(tx, read)?;
    let readers: Vec<SpaceId> = tx
        .prepare("DELETE FROM space_reads WHERE read_id=?1 RETURNING reader_id")?
        .query_map(params![read], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let message = format!(
        "Space {shown} no longer has its worktree on this machine, so this space no longer reads it."
    );
    Ok(
        (readers.into_iter()).fold(FollowUps::default(), |told, reader| {
            told.then(FollowUp::TellAgent(
                reader,
                AlertKind::ReadEnded,
                message.clone(),
            ))
        }),
    )
}
