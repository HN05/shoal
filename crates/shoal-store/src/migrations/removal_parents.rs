//! The preparation of migration 442. A removal names the parent the space
//! had as it went, which earlier releases recorded only in the parent's
//! `child_removed` event: the first one after the removal that names the
//! space.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

pub(super) fn name_parents(db: &Connection) -> Result<()> {
    let removals = {
        let mut reading = db.prepare(
            "SELECT id,space_id,record FROM space_events WHERE kind='removed' ORDER BY id",
        )?;
        let rows = reading.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, space, text) in removals {
        let Ok(Value::Object(mut record)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        record.insert("parent".to_owned(), parent(db, id, &space)?);
        db.execute(
            "UPDATE space_events SET record=?2 WHERE id=?1",
            params![id, Value::Object(record).to_string()],
        )?;
    }
    Ok(())
}

/// The parent that the first `child_removed` event after the removal `id`
/// of `space` names, as a removal's parent names a space; null when no
/// such event follows.
fn parent(db: &Connection, id: i64, space: &str) -> Result<Value> {
    let found: Option<(String, String)> = db
        .query_row(
            "SELECT space_id,record FROM space_events
                WHERE kind='child_removed' AND child_id=?2 AND id>?1 ORDER BY id LIMIT 1",
            params![id, space],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((parent, text)) = found else {
        return Ok(Value::Null);
    };
    let record: Map<String, Value> = serde_json::from_str(&text)?;
    let mut named = json!({"id": parent, "name": record.get("name")});
    if let Some(Value::Object(worktree)) = record.get("worktree") {
        let branch = worktree.get("branch").filter(|branch| !branch.is_null());
        named["worktree"] = match branch {
            Some(branch) => json!({"branch": branch}),
            None => json!({}),
        };
    }
    Ok(named)
}
