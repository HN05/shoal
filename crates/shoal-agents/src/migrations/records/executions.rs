use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, text};

fn by_execution(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "execution_id")?))
}

fn subagent(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::of(&[
        text(record, "execution_id")?,
        text(record, "agent_id")?,
    ]))
}

const fn of_execution(kind: &'static str, rows: &'static str) -> Moved {
    Moved {
        kind,
        rows,
        key: by_execution,
        space: None,
    }
}

const MOVED: &[Moved] = &[
    of_execution(
        "execution_registrations",
        "SELECT execution_id,record FROM execution_registrations",
    ),
    of_execution(
        "execution_stop_requests",
        "SELECT execution_id,record FROM execution_stop_requests",
    ),
    of_execution("agent_stops", "SELECT execution_id,record FROM agent_stops"),
    Moved {
        kind: "execution_subagents",
        rows: "SELECT execution_id,agent_id,record FROM execution_subagents",
        key: subagent,
        space: None,
    },
    of_execution(
        "execution_subagent_requests",
        "SELECT execution_id,record FROM execution_subagent_requests",
    ),
    of_execution(
        "execution_upstream_resets",
        "SELECT execution_id,record FROM execution_upstream_resets",
    ),
    of_execution(
        "execution_unretried_turns",
        "SELECT execution_id,record FROM execution_unretried_turns",
    ),
];

pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
