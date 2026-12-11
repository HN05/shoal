//! The Rust of the migration that moves core's own tables into the store's
//! records. It builds each record as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;

use crate::{Key, kinds::put_moved};

/// Append a record for each handoff, applied report and space that reached
/// the journal's bound, before their tables go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_handoffs(db)?;
    move_applied_reports(db)?;
    move_journal_bounds(db)
}

/// Each handoff, numbered in its space by its row's ID.
fn move_handoffs(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,space_id,session,record FROM agent_handoffs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut handoff = object(&row.get::<_, String>(3)?)?;
        handoff.insert("space_id".into(), Value::from(space.as_str()));
        handoff.insert("number".into(), Value::from(id));
        if let Some(session) = row.get::<_, Option<String>>(2)? {
            handoff.insert("session".into(), Value::from(session));
        }
        let key = Key::of(&[&space, &id.to_string()]);
        put_moved(
            db,
            "agent_handoffs",
            &key,
            Some(&SpaceId::from(space)),
            &handoff,
        )?;
    }
    Ok(())
}

/// Each report the daemon applied, with when.
fn move_applied_reports(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,applied_at FROM applied_reports")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, applied_at): (String, i64) = (row.get(0)?, row.get(1)?);
        let report = Map::from_iter([
            ("id".to_owned(), Value::from(id.as_str())),
            ("applied_at".to_owned(), Value::from(applied_at)),
        ]);
        put_moved(db, "applied_reports", &Key::new(id), None, &report)?;
    }
    Ok(())
}

/// Each space whose journal reached the bound.
fn move_journal_bounds(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,kind,alerted FROM journal_bounds")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, kind): (String, String) = (row.get(0)?, row.get(1)?);
        let mut reached = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("kind".to_owned(), Value::from(kind)),
        ]);
        if row.get::<_, bool>(2)? {
            reached.insert("alerted".into(), Value::from(true));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "journal_bounds",
            &key,
            Some(&SpaceId::from(space)),
            &reached,
        )?;
    }
    Ok(())
}

/// Append a record for each space's reported turn state and turn retry,
/// before their tables go.
pub(super) fn move_turns_into_records(db: &Connection) -> Result<()> {
    move_agent_states(db)?;
    move_turn_retries(db)
}

/// Each space's state, with the execution that reported it.
fn move_agent_states(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,state,execution_id FROM space_agent_state")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, state): (String, String) = (row.get(0)?, row.get(1)?);
        let mut reported = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("state".to_owned(), Value::from(state)),
        ]);
        if let Some(execution) = row.get::<_, Option<String>>(2)? {
            reported.insert("execution_id".into(), Value::from(execution));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "space_agent_state",
            &key,
            Some(&SpaceId::from(space)),
            &reported,
        )?;
    }
    Ok(())
}

/// Each space's retry, with the execution it retries.
fn move_turn_retries(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT space_id,execution_id,delivered FROM space_turn_retries")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, execution): (String, String) = (row.get(0)?, row.get(1)?);
        let mut retry = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("execution_id".to_owned(), Value::from(execution)),
        ]);
        if row.get::<_, bool>(2)? {
            retry.insert("delivered".into(), Value::from(true));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "space_turn_retries",
            &key,
            Some(&SpaceId::from(space)),
            &retry,
        )?;
    }
    Ok(())
}

/// Append a record for each space's link to a parent besides space 0,
/// before the table goes: a space without one is top-level.
pub(super) fn move_parent_links(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT space_id,parent_id,record FROM space_parents
            WHERE parent_id<>'00000000-0000-0000-0000-000000000000'",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, parent): (String, String) = (row.get(0)?, row.get(1)?);
        let mut link = object(&row.get::<_, String>(2)?)?;
        link.insert("space_id".into(), Value::from(space.as_str()));
        link.insert("parent_id".into(), Value::from(parent));
        put_moved(
            db,
            "space_parents",
            &Key::new(space.as_str()),
            Some(&SpaceId::from(space)),
            &link,
        )?;
    }
    Ok(())
}

/// The JSON object `text` holds.
fn object(text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text).context("read a stored record")? {
        Value::Object(object) => Ok(object),
        other => bail!("a record holds {other}, not an object"),
    }
}

/// Each execution, numbered by its row's order, before core stops reading
/// its table.
pub(super) fn move_executions(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT rowid,id,space_id,state,record FROM executions ORDER BY rowid")?;
    let mut rows = statement.query([])?;
    let mut last = 0;
    while let Some(row) = rows.next()? {
        let (number, id, space): (i64, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut execution = object(&row.get::<_, String>(4)?)?;
        execution.insert("id".into(), Value::from(id.as_str()));
        execution.insert("space_id".into(), Value::from(space.as_str()));
        execution.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        execution.insert("number".into(), Value::from(number));
        let space = SpaceId::from(space);
        put_moved(db, "executions", &Key::new(id), Some(&space), &execution)?;
        last = number;
    }
    if last > 0 {
        crate::kind_ids::moved(db, "executions", last)?;
    }
    Ok(())
}
