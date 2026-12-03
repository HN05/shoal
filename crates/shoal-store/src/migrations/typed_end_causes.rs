//! The preparation of migration 431. An `agent_stopped` event's cause that
//! kept text, `protection` or `requested`, becomes the cause the text names,
//! and so does the stop text of each agent and last session a removed space
//! keeps.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

use crate::end_causes;

pub(super) fn type_causes(db: &Connection) -> Result<()> {
    type_events(db)?;
    type_removed_agents(db)
}

/// Rewrite the causes of `agent_stopped` events.
fn type_events(db: &Connection) -> Result<()> {
    let rows = rows::<i64>(
        db,
        "SELECT id,record FROM space_events WHERE kind='agent_stopped'",
    )?;
    for (id, text) in rows {
        let mut record: Value =
            serde_json::from_str(&text).with_context(|| format!("space_events row {id}"))?;
        let Some(cause) = record.pointer_mut("/agent/cause") else {
            continue;
        };
        let reason = match (
            cause.get("kind").and_then(Value::as_str),
            cause.get("reason"),
        ) {
            (Some("protection" | "requested"), Some(Value::String(reason))) => reason.clone(),
            _ => continue,
        };
        *cause = end_causes::cause(&reason, None);
        db.execute(
            "UPDATE space_events SET record=?2 WHERE id=?1",
            params![id, record.to_string()],
        )?;
    }
    Ok(())
}

/// Rewrite the stop text of the stopped agents and last sessions each
/// removed space keeps.
fn type_removed_agents(db: &Connection) -> Result<()> {
    for (id, text) in rows::<String>(db, "SELECT space_id,record FROM removed_spaces")? {
        let mut record: Value =
            serde_json::from_str(&text).with_context(|| format!("removed_spaces row {id}"))?;
        let mut changed = false;
        for agent in entries(&mut record, "agents") {
            if let Some(Value::Object(saved)) = agent.get_mut("record") {
                changed |= type_field(saved, "stop_reason");
            }
        }
        for last in entries(&mut record, "last_sessions") {
            if let Some(Value::Object(stop)) = last.get_mut("stop") {
                changed |= type_field(stop, "reason");
            }
        }
        if changed {
            db.execute(
                "UPDATE removed_spaces SET record=?2 WHERE space_id=?1",
                params![id, record.to_string()],
            )?;
        }
    }
    Ok(())
}

/// The objects of the array `field` of `record`.
fn entries<'a>(
    record: &'a mut Value,
    field: &str,
) -> impl Iterator<Item = &'a mut Map<String, Value>> {
    (record
        .get_mut(field)
        .and_then(Value::as_array_mut)
        .into_iter())
    .flatten()
    .filter_map(Value::as_object_mut)
}

/// Replace the text `field` of `object` with the cause it names, returning
/// whether it held one.
fn type_field(object: &mut Map<String, Value>, field: &str) -> bool {
    match object.remove(field) {
        Some(Value::String(reason)) => {
            object.insert("cause".into(), end_causes::cause(&reason, None));
            true
        }
        Some(other) => {
            object.insert(field.into(), other);
            false
        }
        None => false,
    }
}

/// The key and record of each row `sql` selects.
fn rows<K: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> Result<Vec<(K, String)>> {
    Ok(db
        .prepare(sql)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
