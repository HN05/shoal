//! The move into records of the start each queue entry makes, which goes
//! with core's record of the entry.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, text};

/// A start's key: its entry's ID.
fn by_entry(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "entry_id")?))
}

const ENTRIES: Moved = Moved {
    kind: "queue_entries",
    rows: "SELECT entry_id,record AS record_queued FROM queue_entries",
    key: by_entry,
    space: None,
};

/// Append their records, before their table goes.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    ENTRIES.run(db)
}
