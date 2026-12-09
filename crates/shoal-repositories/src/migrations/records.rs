//! The Rust of the migrations that move the repositories' tables into the
//! store's records. Each builds a record in the shape its kind had at that
//! migration, with a type of its own, which later changes to the kind's
//! type leave alone.
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Map, Value};
use shoal_store::{Key, kinds::put_moved};

/// A grace period as the kind `contribution_grace` first held it.
#[derive(Serialize)]
struct Grace {
    repository: String,
    cleanup_at: Value,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    claimed: bool,
}

/// Append a record for each contribution's grace period, before its table
/// goes.
pub(super) fn move_graces(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT repository_id,claimed,record FROM contribution_grace ORDER BY rowid")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let mut record: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let grace = Grace {
            repository: row.get(0)?,
            cleanup_at: record
                .get_mut("cleanup_at")
                .map(Value::take)
                .unwrap_or_default(),
            claimed: row.get(1)?,
        };
        let key = Key::new(grace.repository.as_str());
        put_moved(db, "contribution_grace", &key, None, &grace)?;
    }
    Ok(())
}

/// Each operation on a repository, under its ID, from core's table, with
/// the last ID the table gave, which the kind goes on from.
pub(super) fn move_operations(db: &Connection) -> Result<()> {
    const KIND: &str = "repository_operations";
    let mut statement = db.prepare(
        "SELECT id,subject,kind,state,claim,record,created_at FROM repository_operations",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut operation = Map::new();
        operation.insert("id".into(), Value::from(id));
        operation.insert("subject".into(), Value::from(row.get::<_, String>(1)?));
        operation.insert("kind".into(), Value::from(row.get::<_, String>(2)?));
        operation.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        if let Some(claim) = row.get::<_, Option<i64>>(4)? {
            operation.insert("claim".into(), Value::from(claim));
        }
        let record: Value = serde_json::from_str(&row.get::<_, String>(5)?)?;
        operation.insert("record".into(), record);
        operation.insert("created_at".into(), Value::from(row.get::<_, i64>(6)?));
        let key = shoal_store::operation_kinds::key(row.get(0)?);
        put_moved(db, KIND, &key, None, &operation)?;
    }
    let last: i64 = db.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name=?1),0)",
        [KIND],
        |row| row.get(0),
    )?;
    match last {
        0 => Ok(()),
        last => shoal_store::kind_ids::moved(db, KIND, last),
    }
}
