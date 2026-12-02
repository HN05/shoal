//! The items whose sections Shoal is yet to write, queued in the
//! transaction that changed their blockers, so a crash before the forge
//! edit leaves no section behind. A row a change queues again while its
//! item is written stays for the next write.
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_store::Write;

pub fn queue<'a>(db: &Write<'_>, items: impl IntoIterator<Item = &'a String>) -> Result<()> {
    let mut queueing = db.prepare_cached(
        "INSERT INTO blocker_section_items(item,pending) VALUES (?1,1)
         ON CONFLICT(item) DO UPDATE SET pending=1",
    )?;
    for item in items {
        queueing.execute([item])?;
    }
    Ok(())
}

/// Every queued item.
pub(super) fn all(db: &Connection) -> Result<Vec<String>> {
    Ok(db
        .prepare_cached("SELECT item FROM blocker_section_items")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record that the write of `item` that starts now covers every change
/// queued so far.
pub(super) fn start(db: &Write<'_>, item: &str) -> Result<()> {
    db.execute(
        "UPDATE blocker_section_items SET pending=0 WHERE item=?1",
        [item],
    )?;
    Ok(())
}

/// Forget `item` unless a change queued it again since its write started.
pub(super) fn written(db: &Write<'_>, item: &str) -> Result<()> {
    db.execute(
        "DELETE FROM blocker_section_items WHERE item=?1 AND pending=0",
        params![item],
    )?;
    Ok(())
}
