//! The rows of `space_completion`: a completion's cleanup error, which a
//! trigger tests, in a column, and the rest of it as its record.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::HandedBack;
use shoal_refs::CommitId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::model::{Completion, EventCause};

shoal_store::stored_record! {
    /// A space's completion, as its row keeps it.
    pub(crate) CompletionRecord(StoredCompletion) in space_completion.record;
    samples = tests::samples();
}

/// What a completion's record holds: each field no column of its row holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCompletion {
    head: CommitId,
    cleanup: bool,
    integrated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    results: Vec<HandedBack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
}

impl StoredCompletion {
    /// The record of `completion`, and its cleanup error, which a column
    /// holds.
    pub(crate) fn split(completion: &Completion) -> (Self, Option<String>) {
        let Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        } = completion.clone();
        let record = Self {
            head,
            cleanup,
            integrated,
            results,
            summary,
        };
        (record, error)
    }

    /// The completion this record keeps, with its cleanup `error`.
    pub(crate) fn completion(self, error: Option<String>) -> Completion {
        let Self {
            head,
            cleanup,
            integrated,
            results,
            summary,
        } = self;
        Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        }
    }
}

/// What a query selects to read a completion.
pub(crate) const COLUMNS: &str = "record,error";

/// Reads the columns [`COLUMNS`] names; none where a join found no
/// completion.
pub(crate) fn completion(row: &Row<'_>) -> rusqlite::Result<Option<Completion>> {
    let Some(record) = row.get::<_, Option<Json<CompletionRecord>>>("record")? else {
        return Ok(None);
    };
    Ok(Some(record.into_inner().completion(row.get("error")?)))
}

/// The completion the record of the space `id` shows: none for one that
/// cannot be read, which is logged, so the failure costs only that
/// completion and not every read of the space. What acts on a completion
/// reads it with [`read`].
pub(crate) fn shown(id: &SpaceId, read: Result<Option<Completion>>) -> Option<Completion> {
    read.unwrap_or_else(|error| {
        crate::log!("completion of space {id} unreadable: {error:#}");
        None
    })
}

pub(crate) fn read(db: &Connection, id: &SpaceId) -> Result<Option<Completion>> {
    Ok(read_with_cause(db, id)?.map(|(completion, _)| completion))
}

/// The completion with what caused it.
pub(crate) fn read_with_cause(
    db: &Connection,
    id: &SpaceId,
) -> Result<Option<(Completion, EventCause)>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS},cause FROM space_completion WHERE space_id=?1"),
            [id],
            |row| Ok(completion(row)?.zip(Some(row.get("cause")?))),
        )
        .optional()?
        .flatten())
}

/// Replaces the space's completion.
pub(crate) fn write(
    db: &Write<'_>,
    id: &SpaceId,
    completion: &Completion,
    cause: EventCause,
) -> Result<()> {
    let (record, error) = StoredCompletion::split(completion);
    db.execute(
        "INSERT INTO space_completion(space_id,record,cause,error) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id) DO UPDATE
         SET record=excluded.record,cause=excluded.cause,error=excluded.error",
        params![id, Json::<CompletionRecord>::new(record), cause, error],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
