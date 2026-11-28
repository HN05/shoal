//! A space's log, read from the journal.
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::EventKind;
use super::log_reader::{Journal, newest_shown};
use crate::store::Store;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::{LogEntry, LogFilter};

/// The newest `limit` events of the space `id`'s log that `filter` shows,
/// oldest first.
pub async fn read(
    store: &Store,
    id: SpaceId,
    filter: LogFilter,
    limit: u32,
) -> Result<Vec<LogEntry>> {
    store
        .read(move |tx| newest_shown(tx, Journal::Space(&id), filter, limit))
        .await
}

/// The removed space `id`, while the journal keeps its removal.
pub async fn removed(store: &Store, id: SpaceId) -> Result<Option<SpaceId>> {
    store
        .read(move |db| Ok(super::removal(db, &id)?.map(|removal| removal.space_id)))
        .await
}

/// The space the removed space `id` was below when it went, as that
/// space's log recorded it.
pub async fn parent_at_removal(store: &Store, id: SpaceId) -> Result<Option<SpaceId>> {
    store
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT space_id FROM space_events
                     WHERE kind=?2 AND child_id=?1
                     ORDER BY id DESC LIMIT 1",
                    params![id, EventKind::ChildRemoved],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
}

#[cfg(test)]
mod tests;
