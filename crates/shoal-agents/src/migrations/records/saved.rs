//! The move into records of what the agents schema keeps of stopped work:
//! what each execution saved for `shoal resume`, and each running agent's
//! session.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, text};

/// The key of a record keyed on its execution alone.
fn by_execution(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "execution_id")?))
}

const MOVED: &[Moved] = &[
    Moved {
        kind: "saved_work",
        rows: "SELECT execution_id,space_id,stage,restorer,claim,record FROM saved_work",
        key: by_execution,
        space: Some("space_id"),
    },
    Moved {
        kind: "agent_sessions",
        rows: "SELECT execution_id,space_id,record FROM agent_sessions",
        key: by_execution,
        space: Some("space_id"),
    },
];

/// Append their records, before their tables go.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
