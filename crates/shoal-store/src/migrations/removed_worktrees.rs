//! The preparation of migration 458. A removal record keeps the mode,
//! permissions and directory of every space beside its other fields, where
//! earlier releases kept them under `chat` for a chat only, and what a
//! workspace's worktree kept under `worktree`, where they kept it beside
//! the other fields.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

/// The fields of a workspace's record that its worktree kept: its
/// checkpoint, base, branch or commit, fork PR and setup.
const WORKTREE_FIELDS: &[&str] = &[
    "checkpoint",
    "base",
    "branch",
    "at",
    "builds_on",
    "setup_skipped",
];

pub(super) fn nest_worktrees(db: &Connection) -> Result<()> {
    let records = {
        let mut reading = db.prepare("SELECT space_id,record FROM removed_spaces")?;
        let rows = reading.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, text) in records {
        let Ok(Value::Object(record)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        db.execute(
            "UPDATE removed_spaces SET record=?2 WHERE space_id=?1",
            params![id, Value::Object(reshaped(record)).to_string()],
        )?;
    }
    Ok(())
}

/// A chat's `chat` fields beside the others; a workspace's worktree fields
/// under `worktree`.
fn reshaped(mut record: Map<String, Value>) -> Map<String, Value> {
    if let Some(Value::Object(chat)) = record.remove("chat") {
        record.extend(chat);
        return record;
    }
    let worktree: Map<String, Value> = (WORKTREE_FIELDS.iter())
        .filter_map(|field| Some(((*field).to_owned(), record.remove(*field)?)))
        .collect();
    if !worktree.is_empty() {
        record.insert("worktree".to_owned(), Value::Object(worktree));
    }
    record
}
