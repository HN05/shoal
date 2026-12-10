//! The move of the agents' operations into their operations kind, whose
//! records keep each row's columns as fields and its IDs going on from the
//! table's.
use anyhow::{Context, Result};
use rusqlite::{Connection, Row};
use serde_json::{Value, json};
use shoal_store::operations::OperationId;
use shoal_store::{kind_ids, kinds::put_moved, operation_kinds};

/// The kind, which takes the table's name.
const KIND: &str = "agent_operations";

pub(in crate::migrations) fn move_into_records(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,subject,kind,state,claim,record,created_at FROM agent_operations")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: OperationId = row.get("id")?;
        let key = operation_kinds::key(id);
        put_moved(db, KIND, &key, None, &operation(row)?)
            .with_context(|| format!("move operation {id}"))?;
    }
    match last_given(db)? {
        0 => Ok(()),
        last => kind_ids::moved(db, KIND, last),
    }
}

/// The operation `row` holds, as its kind's record.
fn operation(row: &Row<'_>) -> Result<Value> {
    let record: Value = serde_json::from_str(&row.get::<_, String>("record")?)?;
    let mut operation = json!({
        "id": row.get::<_, i64>("id")?,
        "subject": row.get::<_, String>("subject")?,
        "kind": row.get::<_, String>("kind")?,
        "state": row.get::<_, String>("state")?,
        "record": record,
        "created_at": row.get::<_, i64>("created_at")?,
    });
    if let Some(claim) = row.get::<_, Option<i64>>("claim")? {
        operation["claim"] = claim.into();
    }
    Ok(operation)
}

/// The last ID the table gave, which an operation that finished may have
/// taken: its `AUTOINCREMENT` never gives it again. None given is 0, which
/// leaves the kind to number from the start.
fn last_given(db: &Connection) -> Result<i64> {
    let given = db.query_row(
        "SELECT coalesce(max(seq),0) FROM sqlite_sequence WHERE name='agent_operations'",
        [],
        |row| row.get(0),
    )?;
    Ok(given)
}
