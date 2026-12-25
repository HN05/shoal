use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, text};

fn the_machine(_: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new("machine"))
}

fn field(record: &Map<String, Value>, name: &str) -> Result<Key> {
    Ok(Key::new(text(record, name)?))
}

fn environment(record: &Map<String, Value>) -> Result<Key> {
    let kept = record.get("environment").cloned().unwrap_or_default();
    let environment = serde_json::to_string(&kept)?;
    Ok(Key::of(&[text(record, "repository_id")?, &environment]))
}

const MOVED: &[Moved] = &[
    Moved {
        kind: "machine_pause",
        rows: "SELECT record FROM machine_pause",
        key: the_machine,
        space: None,
    },
    Moved {
        kind: "machine_caffeine",
        rows: "SELECT level,record FROM machine_caffeine",
        key: the_machine,
        space: None,
    },
    Moved {
        kind: "started_launches",
        rows: "SELECT entry_id,record FROM started_launches",
        key: |record| field(record, "entry_id"),
        space: None,
    },
    Moved {
        kind: "session_cleanup",
        rows: "SELECT id,owner AS record_owner,origin AS record_origin FROM session_cleanup",
        key: |record| field(record, "id"),
        space: None,
    },
    Moved {
        kind: "repository_agent_environments",
        rows: "SELECT repository_id,environment AS record_environment
            FROM repository_agent_environments",
        key: environment,
        space: None,
    },
];

pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
