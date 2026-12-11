//! The move into records of the waits of the entries admission started,
//! numbered in the order their rows were recorded.
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::{Key, kind_ids};

use super::Moved;

const KIND: &str = "queue_waits";

/// A wait's key: its number.
fn by_number(record: &Map<String, Value>) -> Result<Key> {
    let number =
        (record.get("number").and_then(Value::as_i64)).context("a wait without a number")?;
    Ok(Key::new(format!("{number:020}")))
}

const WAITS: Moved = Moved {
    kind: KIND,
    rows: "SELECT rowid AS number,started_at,record FROM queue_waits ORDER BY rowid",
    key: by_number,
    space: None,
};

/// Append their records, before their table goes, from which the kind's
/// sequence goes on.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    WAITS.run(db)?;
    let last: i64 = db.query_row(
        "SELECT coalesce(max(rowid),0) FROM queue_waits",
        [],
        |row| row.get(0),
    )?;
    match last {
        0 => Ok(()),
        last => kind_ids::moved(db, KIND, last),
    }
}
