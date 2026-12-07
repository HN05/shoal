//! The move into records of what the agents schema keeps of each space
//! beside its executions: its agent's sleep, timer, engagement, reply times
//! and OOM kills, and its places with their watchers.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_store::Key;

use super::{Moved, by_space, text};

/// A reply time's key: its number, padded so that keys sort as numbers do.
fn reply(record: &Map<String, Value>) -> Result<Key> {
    let number = record.get("number").and_then(Value::as_u64).unwrap_or(0);
    Ok(Key::new(format!("{number:020}")))
}

/// An owned place's key: its host, server and ID.
fn owned_place(record: &Map<String, Value>) -> Result<Key> {
    let parts = ["origin_host", "server", "origin_place"].map(|name| text(record, name));
    let [host, server, place] = parts;
    Ok(Key::of(&[host?, server?, place?]))
}

/// A place watcher's key: its workspace and place.
fn watcher(record: &Map<String, Value>) -> Result<Key> {
    let parts = ["space_id", "host", "server", "place"].map(|name| text(record, name));
    let [space, host, server, place] = parts;
    Ok(Key::of(&[space?, host?, server?, place?]))
}

const MOVED: &[Moved] = &[
    Moved {
        kind: "space_sleep",
        rows: "SELECT space_id,sleep FROM space_sleep",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "space_wake_timers",
        rows: "SELECT space_id,record FROM space_wake_timers",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "space_engagement",
        rows: "SELECT space_id,record FROM space_engagement",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "reply_times",
        rows: "SELECT id AS number,space_id,record FROM reply_times",
        key: reply,
        space: None,
    },
    Moved {
        kind: "agent_oom_kills",
        rows: "SELECT space_id,kills,record FROM agent_oom_kills",
        key: by_space,
        space: Some("space_id"),
    },
    Moved {
        kind: "owned_places",
        rows: "SELECT origin_host,server,origin_place,record FROM owned_places",
        key: owned_place,
        space: None,
    },
    Moved {
        kind: "place_watchers",
        rows: "SELECT space_id,host,server,place,record FROM place_watchers",
        key: watcher,
        space: Some("space_id"),
    },
];

/// Append their records, before their tables go.
pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    MOVED.iter().try_for_each(|moved| moved.run(db))
}
