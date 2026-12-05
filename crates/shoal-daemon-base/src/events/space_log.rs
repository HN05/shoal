//! A space's log, read from the journal.
use super::log_reader::{Journal, newest_shown};
use super::{EventKind, SpaceEvent};
use crate::store::Store;
use anyhow::Result;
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
        .read_log(move |tx| newest_shown(tx, Journal::Space(&id), filter, limit))
        .await
}

/// The removed space `id`, while the journal keeps its removal.
pub async fn removed(store: &Store, id: SpaceId) -> Result<Option<SpaceId>> {
    store
        .read_log(move |db| Ok(super::removal(db, &id)?.map(|removal| removal.space_id)))
        .await
}

/// The space the removed space `id` was below when it went, as its
/// removal recorded it.
pub async fn parent_at_removal(store: &Store, id: SpaceId) -> Result<Option<SpaceId>> {
    store
        .read_log(move |db| {
            let removal = super::newest_of(db, &id, &[EventKind::Removed])?;
            Ok(match removal.map(|removal| removal.event) {
                Some(SpaceEvent::Removed { parent }) => parent.map(|parent| parent.id),
                _ => None,
            })
        })
        .await
}

#[cfg(test)]
mod tests;
