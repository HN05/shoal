//! Which thread each space's agent works for, which its next edits are
//! for.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

/// The thread the space `space`'s agent works for now.
pub fn current_thread(db: &Connection, space: &SpaceId) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT thread_id FROM space_current_thread WHERE space_id=?1",
            [space],
            |row| row.get(0),
        )
        .optional()?)
}

/// Record that the space `space`'s agent works for the thread `thread`,
/// or none.
pub(in crate::edits) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<i64>) -> Result<()> {
    match thread {
        Some(thread) => tx.execute(
            "INSERT INTO space_current_thread(space_id,thread_id) VALUES (?1,?2)
                ON CONFLICT(space_id) DO UPDATE SET thread_id=excluded.thread_id",
            params![space, thread],
        )?,
        None => tx.execute(
            "DELETE FROM space_current_thread WHERE space_id=?1",
            [space],
        )?,
    };
    Ok(())
}

/// Stop the spaces whose agents work for the thread `thread` doing so once
/// it is resolved, or once it is neither held nor opened by their space.
pub(crate) fn drop_stale_switches(tx: &Write<'_>, thread: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM space_current_thread WHERE thread_id=?1 AND EXISTS (
            SELECT 1 FROM thread_states t WHERE t.id=?1 AND (t.outcome IS NOT NULL
                OR (space_current_thread.space_id IS NOT t.holder_id
                    AND space_current_thread.space_id IS NOT t.space_id)))",
        [thread],
    )?;
    Ok(())
}
