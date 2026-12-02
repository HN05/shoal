//! How shoal-agents reads and changes the record of a queue entry.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_store::Write;
pub use shoal_store::queue_entries::{EntryRecord, StoredEntry};
use shoal_store::records::Json;

/// What a launch the entry `record` keeps plans.
pub fn planned(record: StoredEntry) -> super::PlannedFields {
    super::PlannedFields {
        agent: record.agent,
        mode: record.mode,
        issue_title: record.issue_title,
    }
}

/// The record `row` keeps.
pub fn of(row: &Row<'_>) -> rusqlite::Result<StoredEntry> {
    Ok(row.get::<_, Json<EntryRecord>>("record")?.into_inner())
}

/// The record of the entry `id`, while it is in the queue.
pub fn get(db: &Connection, id: &QueueEntryId) -> Result<Option<StoredEntry>> {
    Ok(db
        .query_row("SELECT record FROM agent_queue WHERE id=?1", [id], of)
        .optional()?)
}

/// Change the record of the entry `id` as `change` does, while it is in the
/// queue. Whether it is.
pub fn update(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredEntry),
) -> Result<bool> {
    let Some(mut record) = get(tx, id)? else {
        return Ok(false);
    };
    change(&mut record);
    tx.execute(
        "UPDATE agent_queue SET record=?2 WHERE id=?1",
        params![id, record.json()],
    )?;
    Ok(true)
}
