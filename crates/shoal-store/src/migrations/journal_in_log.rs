//! The preparation of migration 443. The journal's events move into the
//! change log in order, each a journal entry with its space and kind in its
//! header and its record as its body. An event keeps its ID as its sequence
//! number, after any entry the log holds already, so a follower's cursor
//! and the mark of what retention pruned keep their meaning. History older
//! than the resume window is packed into blocks.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::Value;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use crate::log::{self, Change, NewEntry, Sequence};

pub(super) fn move_events(db: &Connection) -> Result<()> {
    log::dictionaries::insert_shipped_of(db, log::dictionaries::BEFORE_USAGE)?;
    let offset = log::last_sequence(db)?.get();
    let mut reading =
        db.prepare("SELECT id,created_at,space_id,kind,record FROM space_events ORDER BY id")?;
    let mut rows = reading.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let at: UnixTime = row.get(1)?;
        let space: Option<SpaceId> = row.get(2)?;
        let kind: String = row.get(3)?;
        let record: Value = serde_json::from_str(&row.get::<_, String>(4)?)
            .with_context(|| format!("journal event {id} holds no JSON"))?;
        let entry = NewEntry {
            at,
            space: space.as_ref(),
            thread: None,
            change: Change::Journal {
                kind: &kind,
                value: &record,
            },
        };
        log::append_at(db, Sequence::new(id + offset), &entry)?;
    }
    keep_numbering(db, offset)?;
    log::pack_all(db, UnixTime::now())
}

/// Number the log's next entry after every event the journal numbered,
/// those retention deleted included, and keep what it pruned in the log's
/// numbers.
fn keep_numbering(db: &Connection, offset: i64) -> Result<()> {
    db.execute("UPDATE journal_pruned SET id=id+?1 WHERE id>0", [offset])?;
    let last: i64 = db.query_row(
        "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name='space_events'),0)+?1,
            COALESCE((SELECT seq FROM sqlite_sequence WHERE name='log'),0))",
        [offset],
        |row| row.get(0),
    )?;
    db.execute("DELETE FROM sqlite_sequence WHERE name='log'", [])?;
    db.execute(
        "INSERT INTO sqlite_sequence(name,seq) VALUES ('log',?1)",
        params![last],
    )?;
    Ok(())
}
