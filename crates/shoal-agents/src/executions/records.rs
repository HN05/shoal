//! An execution's record, which shoal-agents changes by reading it, changing
//! its fields and writing it back in one transaction.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::records::Json;
use shoal_store::{ExecutionRecord, StoredExecution, Write};

/// The record of the execution `id`, while it exists.
pub fn get(db: &Connection, id: &ExecutionId) -> Result<Option<StoredExecution>> {
    let record = db
        .query_row("SELECT record FROM executions WHERE id=?1", [id], |row| {
            row.get::<_, Json<ExecutionRecord>>(0)
        })
        .optional()?;
    Ok(record.map(Json::into_inner))
}

/// Change the record of the execution `id` as `change` does, while it
/// exists. Whether it exists.
pub fn update(
    tx: &Write<'_>,
    id: &ExecutionId,
    change: impl FnOnce(&mut StoredExecution),
) -> Result<bool> {
    let Some(mut record) = get(tx, id)? else {
        return Ok(false);
    };
    change(&mut record);
    tx.execute(
        "UPDATE executions SET record=?2 WHERE id=?1",
        params![id, Json::<ExecutionRecord>::new(record)],
    )?;
    Ok(true)
}
