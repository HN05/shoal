//! The preparation of agents migration 9. A protection stop's reason and
//! what its restore waited for, and those a restore Shoal queued on its own
//! keeps, become the cause the reason names and whether the agent stopped
//! between turns.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Map, Value};
use shoal_store::end_causes;

pub(super) fn type_causes(db: &Connection) -> Result<()> {
    type_stops(db)?;
    type_restores(db)
}

/// Rewrite the record of each protection stop.
fn type_stops(db: &Connection) -> Result<()> {
    for (id, text) in rows(db, "SELECT execution_id,record FROM agent_stops")? {
        let mut stop = object(&text).with_context(|| format!("agent_stops row {id}"))?;
        if type_fields(&mut stop, "reason", "resumes_when") {
            db.execute(
                "UPDATE agent_stops SET record=?2 WHERE execution_id=?1",
                params![id, Value::Object(stop).to_string()],
            )?;
        }
    }
    Ok(())
}

/// Rewrite the stop each queue entry's record keeps.
fn type_restores(db: &Connection) -> Result<()> {
    for (id, text) in rows(db, "SELECT entry_id,record FROM queue_entries")? {
        let mut queued = object(&text).with_context(|| format!("queue_entries row {id}"))?;
        let Some(Value::Object(entry)) = queued.get_mut("entry") else {
            continue;
        };
        if type_fields(entry, "stop_reason", "wakes_when") {
            db.execute(
                "UPDATE queue_entries SET record=?2 WHERE entry_id=?1",
                params![id, Value::Object(queued).to_string()],
            )?;
        }
    }
    Ok(())
}

/// Replace the text of `reason` and `wakes` in `record` with the cause they
/// name and whether the agent stopped between turns, returning whether
/// `record` held a reason.
fn type_fields(record: &mut Map<String, Value>, reason: &str, wakes: &str) -> bool {
    let wakes = match record.remove(wakes) {
        Some(Value::String(wakes)) => Some(wakes),
        _ => None,
    };
    let Some(Value::String(reason)) = record.remove(reason) else {
        return false;
    };
    let cause = end_causes::cause(&reason, wakes.as_deref());
    record.insert("cause".into(), cause);
    if wakes.as_deref().is_some_and(end_causes::between_turns) {
        record.insert("between_turns".into(), Value::Bool(true));
    }
    true
}

fn object(text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text)? {
        Value::Object(object) => Ok(object),
        _ => anyhow::bail!("the record is no JSON object"),
    }
}

/// The key and record of each row `sql` selects.
fn rows(db: &Connection, sql: &str) -> Result<Vec<(String, String)>> {
    Ok(db
        .prepare(sql)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
