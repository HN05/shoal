//! The Rust of the migrations that move the spaces schema's tables into
//! the store's records. Each builds its records as JSON in the shape the
//! kinds had at that migration, which later changes to the kinds' types
//! leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Key,
    kinds::{kept_moved, put_moved, remove_moved},
};

/// Append a record of the operations kind of the same name for each row of
/// the operations table `table`, under its ID, with the last ID the table
/// gave, which the kind goes on from.
fn move_operations(db: &Connection, table: &str) -> Result<()> {
    let mut statement = db.prepare(&format!(
        "SELECT id,subject,kind,state,claim,record,created_at FROM {table}"
    ))?;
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
        operation.insert("record".into(), Value::Object(object(row, 5)?));
        operation.insert("created_at".into(), Value::from(row.get::<_, i64>(6)?));
        let key = shoal_store::operation_kinds::key(row.get(0)?);
        put_moved(db, table, &key, None, &operation)?;
    }
    move_last_id(db, table)
}

/// Append the last ID the table `table` gave as that of the kind of the
/// same name, which goes on from it. A table that gave none leaves the kind
/// to number from 1, as a new database's does.
fn move_last_id(db: &Connection, table: &str) -> Result<()> {
    let last: i64 = db.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name=?1),0)",
        [table],
        |row| row.get(0),
    )?;
    if last == 0 {
        return Ok(());
    }
    shoal_store::kind_ids::moved(db, table, last)
}

/// Append a record for each operation on a space, under its ID, with the
/// last ID the table gave, which the kind goes on from, and one for each
/// space a move takes. Core keeps the tables, unread, until the floor
/// passes this migration.
pub(super) fn move_space_operations(db: &Connection) -> Result<()> {
    move_operations(db, "space_operations")?;
    move_taken_spaces(db)
}

/// Append a record for each space's completion. Core keeps the table,
/// unread, until the floor passes this migration.
pub(super) fn move_completions(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM space_completion")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut completion = object(row, 1)?;
        completion.insert("space_id".into(), Value::from(space.as_str()));
        put_space(db, "space_completion", space, &completion)?;
    }
    Ok(())
}

/// Each pending worktree's plan, which its workspace's row kept.
pub(super) fn move_pending_plans(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,pending_plan FROM workspaces WHERE pending_plan IS NOT NULL")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut plan = object(row, 1)?;
        plan.insert("workspace_id".into(), Value::from(workspace.as_str()));
        put_space(db, "pending_plans", workspace, &plan)?;
    }
    Ok(())
}

/// What each removal record keeps beside core's record of its removed
/// space.
pub(super) fn move_removal_records(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM removed_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut removal = object(row, 1)?;
        removal.insert("space_id".into(), Value::from(space.as_str()));
        put_space(db, "removal_records", space, &removal)?;
    }
    Ok(())
}

/// Each space a move takes.
fn move_taken_spaces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,operation_id FROM moving_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let operation: shoal_store::operations::OperationId = row.get(1)?;
        let mut taken = Map::new();
        taken.insert("space_id".into(), Value::from(space.as_str()));
        taken.insert("operation_id".into(), Value::from(row.get::<_, i64>(1)?));
        let key = shoal_store::operation_kinds::key(operation);
        let key = Key::of(&[&space, key.as_str()]);
        put_moved(
            db,
            "moving_spaces",
            &key,
            Some(&SpaceId::from(space)),
            &taken,
        )?;
    }
    Ok(())
}

/// Give each space write access to its worktree, which it holds, and turn
/// each reading of another space's worktree into read access, which leaves
/// the readings' kind empty. A worktree keeps its space's ID as its own.
pub(super) fn grant_worktree_accesses(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id FROM workspaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        put_access(db, &id, &id, "write", true)?;
    }
    for (key, reading) in kept_moved::<Map<String, Value>>(db, "space_reads")? {
        let (Some(reader), Some(read)) = (
            reading.get("reader_id").and_then(Value::as_str),
            reading.get("read_id").and_then(Value::as_str),
        ) else {
            bail!("a reading {key} that names no reader or no worktree");
        };
        put_access(db, reader, read, "read", false)?;
        remove_moved(
            db,
            "space_reads",
            &key,
            Some(&SpaceId::from(reader.to_owned())),
        )?;
    }
    Ok(())
}

/// Append the access of `space` to `worktree`.
fn put_access(
    db: &Connection,
    space: &str,
    worktree: &str,
    access: &str,
    hold: bool,
) -> Result<()> {
    let mut record = Map::new();
    record.insert("space_id".into(), Value::from(space));
    record.insert("worktree_id".into(), Value::from(worktree));
    record.insert("access".into(), Value::from(access));
    if hold {
        record.insert("hold".into(), Value::from(true));
    }
    let key = Key::of(&[space, worktree]);
    put_moved(
        db,
        "worktree_accesses",
        &key,
        Some(&SpaceId::from(space.to_owned())),
        &record,
    )
}

/// Append `record` as the record of `kind` that the space `space` keys.
fn put_space(
    db: &Connection,
    kind: &str,
    space: String,
    record: &Map<String, Value>,
) -> Result<()> {
    let key = Key::new(space.as_str());
    put_moved(db, kind, &key, Some(&SpaceId::from(space)), record)
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
