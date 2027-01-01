use super::log_reader::{Journal, Shown, newest_shown};
use super::{EventKind, SpaceEvent};
use crate::store::Store;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::LogFilter;

pub async fn read(store: &Store, id: SpaceId, filter: LogFilter, limit: u32) -> Result<Shown> {
    store
        .read_log(move |tx| newest_shown(tx, Journal::Space(&id), filter, limit))
        .await
}

pub async fn removed(store: &Store, id: SpaceId) -> Result<Option<SpaceId>> {
    store
        .read_log(move |db| Ok(super::removal(db, &id)?.map(|removal| removal.space_id)))
        .await
}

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
