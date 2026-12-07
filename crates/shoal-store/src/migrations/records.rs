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

/// The JSON object `text` holds.
fn object(text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text).context("read a stored record")? {
        Value::Object(object) => Ok(object),
        other => bail!("a record holds {other}, not an object"),
    }
}
