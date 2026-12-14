//! The Rust of the migrations that move the daemon base's tables into the
//! store's records. Each builds its records as JSON in the shape the kinds
//! had at that migration, which later changes to the kinds' types leave
//! alone.
use anyhow::{Context, Result};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};

use shoal_store::{Key, kinds::put_moved};

/// Append a record for each claim, with its mode and subjects, and go on
/// with the IDs the claims table gave, before the tables of the claims'
/// state and subjects go.
pub(super) fn move_claims(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,mode,record FROM claim_states ORDER BY id")?;
    let mut subjects =
        db.prepare("SELECT subject FROM claim_subjects WHERE claim=?1 ORDER BY subject")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut claim = object(row, 2)?;
        let held = subjects.query_map([id], |row| row.get::<_, String>(0))?;
        let held: Vec<Value> = held
            .map(|subject| subject.map(Value::from))
            .collect::<rusqlite::Result<_>>()?;
        claim.insert("id".into(), Value::from(id));
        claim.insert("mode".into(), Value::from(row.get::<_, String>(1)?));
        claim.insert("subjects".into(), Value::Array(held));
        put_moved(db, "claims", &Key::new(id.to_string()), None, &claim)?;
    }
    let last: i64 = db.query_row(
        "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name='claims'), 0),
            COALESCE((SELECT MAX(id) FROM claims), 0))",
        [],
        |row| row.get(0),
    )?;
    match last {
        0 => Ok(()),
        last => shoal_store::kind_ids::moved(db, "claims", last),
    }
}

/// The JSON object that column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let text: String = row.get(at)?;
    match serde_json::from_str(&text)? {
        Value::Object(object) => Ok(object),
        other => Err(anyhow::anyhow!("a record holds {other}, not an object"))
            .context("read a stored record"),
    }
}
