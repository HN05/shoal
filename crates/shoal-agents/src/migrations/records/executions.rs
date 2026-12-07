//! The move into records of what the agents schema keeps of each execution:
//! its registration, the stop asked of it, its agent's protection stop,
//! subagents and subagents' last request, and its upstream's reset and
//! unretried turn.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, text};

/// The key of a record keyed on its execution alone.
fn by_execution(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "execution_id")?))
}

/// A subagent's key: its execution and ID.
fn subagent(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::of(&[
        text(record, "execution_id")?,
        text(record, "agent_id")?,
    ]))
}

/// A table keyed on its execution, whose rows keep a record beside it.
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

/// Append their records, before their tables go.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
