//! The rows of `space_completion`: each space's completion, with its cause
//! and cleanup error, as its record. Its writer journals the completion.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::model::HandedBack;
use shoal_refs::CommitId;
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::records::Json;
use std::collections::HashMap;

use crate::model::{Completion, EventCause};

shoal_store::stored_record! {
    /// A space's completion, as its row keeps it.
    CompletionRecord(StoredRow) in space_completion.record;
    samples = tests::samples();
}

/// What a completion's row keeps.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredRow {
    #[serde(flatten)]
    completion: StoredCompletion,
    cause: EventCause,
    /// Why its cleanup failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// A completion without its cause and cleanup error, which a row and a
/// conversion keep beside it.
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
pub(crate) const COLUMNS: &str = "record";

/// Reads the columns [`COLUMNS`] names; none where a join found no
/// completion.
pub(crate) fn completion(row: &Row<'_>) -> rusqlite::Result<Option<Completion>> {
    Ok(stored_row(row)?.map(|stored| stored.completion.completion(stored.error)))
}

fn stored_row(row: &Row<'_>) -> rusqlite::Result<Option<StoredRow>> {
    let record = row.get::<_, Option<Json<CompletionRecord>>>("record")?;
    Ok(record.map(Json::into_inner))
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

/// The completion of each space `among` covers that has one, as [`read`]
/// reads it: an error for one that does not decode.
pub(crate) fn read_among(
    db: &Connection,
    among: &Among,
) -> Result<HashMap<SpaceId, Result<Completion>>> {
    let sql = format!(
        "SELECT space_id,{COLUMNS} FROM space_completion WHERE {}",
        Among::condition("space_id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok((row.get::<_, SpaceId>(0)?, stored_row(row)))
    })?;
    let mut completions = HashMap::new();
    for row in rows {
        let (id, stored) = row?;
        let read = match stored {
            Ok(Some(stored)) => Ok(stored.completion.completion(stored.error)),
            Ok(None) => continue,
            Err(error) => Err(error.into()),
        };
        completions.insert(id, read);
    }
    Ok(completions)
}

pub(crate) fn read(db: &Connection, id: &SpaceId) -> Result<Option<Completion>> {
    Ok(read_with_cause(db, id)?.map(|(completion, _)| completion))
}

/// The completion with what caused it.
pub(crate) fn read_with_cause(
    db: &Connection,
    id: &SpaceId,
) -> Result<Option<(Completion, EventCause)>> {
    let stored = stored(db, id)?;
    Ok(stored.map(|stored| (stored.completion.completion(stored.error), stored.cause)))
}

fn stored(db: &Connection, id: &SpaceId) -> Result<Option<StoredRow>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS} FROM space_completion WHERE space_id=?1"),
            [id],
            stored_row,
        )
        .optional()?
        .flatten())
}

/// Replaces the space's completion, and journals it unless it replaces
/// one with a cleanup error.
pub(crate) fn write(
    db: &Write<'_>,
    id: &SpaceId,
    completion: &Completion,
    cause: EventCause,
) -> Result<()> {
    let (completion, error) = StoredCompletion::split(completion);
    let journaled = journals(stored(db, id)?.is_some(), error.as_deref());
    put(
        db,
        id,
        &StoredRow {
            completion,
            cause,
            error,
        },
    )?;
    if journaled {
        shoal_store::journal::append_caused(db, id, SpaceEvent::Completed, Some(cause), None)?;
    }
    Ok(())
}

/// Whether writing a completion journals it: a first one always does, and
/// one that replaces another only without a cleanup error.
fn journals(replaces: bool, error: Option<&str>) -> bool {
    !replaces || error.is_none()
}

/// Record that the cleanup of the space `id`'s completion failed with
/// `error`, which journals nothing.
pub(crate) fn record_error(db: &Write<'_>, id: &SpaceId, error: String) -> Result<()> {
    let Some(mut stored) = stored(db, id)? else {
        return Ok(());
    };
    stored.error = Some(error);
    put(db, id, &stored)
}

fn put(db: &Write<'_>, id: &SpaceId, stored: &StoredRow) -> Result<()> {
    db.execute(
        "INSERT INTO space_completion(space_id,record) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<CompletionRecord>::new(stored.clone())],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
