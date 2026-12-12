//! The Rust of the migration that moves the gate's tables into the store's
//! records. It builds each record as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kind_ids, kinds::put_moved};

/// Append a record for each session and verdict, before their tables go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_sessions(db)?;
    move_verdicts(db)?;
    move_verdict_ids(db)
}

/// Each session, its columns in its record.
fn move_sessions(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,subject,record FROM gate_subject_sessions")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, subject): (String, String) = (row.get(0)?, row.get(1)?);
        let mut session = object(row, 2)?;
        session.insert("space_id".into(), Value::from(space.as_str()));
        session.insert("subject".into(), Value::from(subject.as_str()));
        let key = Key::of(&[&space, &subject]);
        let space = SpaceId::from(space);
        put_moved(db, "gate_subject_sessions", &key, Some(&space), &session)?;
    }
    Ok(())
}

/// Each verdict, its columns in its record.
fn move_verdicts(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,space_id,action,verdict,record FROM gate_action_verdicts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut verdict = object(row, 4)?;
        verdict.insert("id".into(), Value::from(id));
        verdict.insert("space_id".into(), Value::from(space.as_str()));
        verdict.insert("action".into(), Value::from(row.get::<_, String>(2)?));
        verdict.insert("verdict".into(), Value::from(row.get::<_, String>(3)?));
        let key = Key::new(format!("{id:020}"));
        let space = SpaceId::from(space);
        put_moved(db, "gate_action_verdicts", &key, Some(&space), &verdict)?;
    }
    Ok(())
}

/// The verdicts' kind goes on from the last ID their table gave.
fn move_verdict_ids(db: &Connection) -> Result<()> {
    let last: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='gate_action_verdicts'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match last.filter(|last| *last > 0) {
        Some(last) => kind_ids::moved(db, "gate_action_verdicts", last),
        None => Ok(()),
    }
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let text: String = row.get(at)?;
    let value: Value = serde_json::from_str(&text)?;
    let Value::Object(object) = value else {
        anyhow::bail!("a record that is no JSON object: {text}");
    };
    Ok(object)
}
