//! Retention of state entries: one goes once it is older than the resume
//! window and a snapshot holds its change. The store records the last one
//! it removed, so a reader whose cursor is older resyncs.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_protocol::time::UnixTime;

use super::{EntryClass, RESUME_WINDOW, Sequence};
use crate::Store;

/// Remove each state entry that is older than the resume window at `now`
/// and than the latest snapshot.
pub async fn forget_state(store: &Store, now: UnixTime) -> Result<()> {
    let before = now - RESUME_WINDOW;
    store.write(move |tx| forget_state_before(tx, before)).await
}

/// Remove each state entry before `before` that the latest snapshot holds,
/// and record the last one.
pub(crate) fn forget_state_before(tx: &Connection, before: UnixTime) -> Result<()> {
    let through: Option<Sequence> = tx.query_row(
        "SELECT max(sequence) FROM log WHERE class=?1 AND at<?2
            AND sequence<=(SELECT max(sequence) FROM snapshots)",
        params![EntryClass::State, before],
        |row| row.get(0),
    )?;
    let Some(through) = through else {
        return Ok(());
    };
    tx.execute(
        "DELETE FROM log WHERE class=?1 AND sequence<=?2",
        params![EntryClass::State, through],
    )?;
    mark_forgotten(tx, EntryClass::State, through)
}

/// Record that retention removed the entries of `class` through
/// `through`, unless it recorded a later one.
pub(crate) fn mark_forgotten(tx: &Connection, class: EntryClass, through: Sequence) -> Result<()> {
    tx.execute(
        "INSERT INTO log_forgotten(class,through) VALUES (?1,?2)
            ON CONFLICT(class) DO UPDATE SET through=max(through,excluded.through)",
        params![class, through],
    )?;
    Ok(())
}

/// The last entry of `class` retention removed, before which a reader's
/// cursor misses changes; [`Sequence::START`] before any.
pub fn forgotten(db: &Connection, class: EntryClass) -> Result<Sequence> {
    let through = (db.query_row(
        "SELECT through FROM log_forgotten WHERE class=?1",
        [class],
        |row| row.get(0),
    ))
    .optional()?;
    Ok(through.unwrap_or(Sequence::START))
}
