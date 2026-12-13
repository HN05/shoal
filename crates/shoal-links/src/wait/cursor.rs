//! An item's record on a space's watch cursor. Unacknowledged updates are
//! stored apart from what the watch saw, so reading them reads none of the
//! item's history.
use anyhow::Result;
use shoal_forge::updates::WatchRecord;
use shoal_forge_types::items::reference::ItemRef;
use shoal_forge_types::updates::{Update, UpdateKind};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

use super::records::{
    CursorKind, CursorWriter, PENDING_BY_SPACE, PendingKind, PendingWriter, StoredCursor,
    StoredPending, key,
};

/// The item's record on the workspace's watch cursor, if it has one: what
/// its watch saw of the item, or updates queued from it before any watch did.
pub fn cursor_record(state: &State, id: &SpaceId, url: &str) -> Option<WatchRecord> {
    let stored = state.get::<CursorKind>(&key(id, url));
    let pending = pending_updates(state, id, url);
    if stored.is_none() && pending.is_empty() {
        return None;
    }
    let mut record = stored
        .map(|stored| stored.record.clone().with_state(stored.state))
        .unwrap_or_default();
    record.pending = pending;
    Some(record)
}

/// The spaces whose watch cursors follow the item at `url`, each with the
/// URL its cursor names it by: any URL with the item's identity, whatever
/// its scheme or letter case, or else `url` itself.
pub fn item_cursors(state: &State, url: &str) -> Vec<(SpaceId, String)> {
    let identity = |url: &str| url.parse::<ItemRef>().ok().map(|item| item.identity());
    let wanted = identity(url);
    (state.all::<CursorKind>())
        .filter(|cursor| match &wanted {
            Some(wanted) => identity(&cursor.url).as_ref() == Some(wanted),
            None => cursor.url == url,
        })
        .map(|cursor| (cursor.space_id.clone(), cursor.url.clone()))
        .collect()
}

/// Store `record` as the item's record on the workspace's watch cursor.
pub fn save_cursor_record(
    tx: &Write<'_>,
    id: &SpaceId,
    url: &str,
    record: &WatchRecord,
) -> Result<()> {
    let cursor = StoredCursor {
        space_id: id.clone(),
        url: url.to_owned(),
        state: record.snapshot.state(),
        record: record.kept(),
    };
    tx.put(&CursorWriter::new(), cursor);
    if let Some(title) = record.snapshot.title() {
        crate::linked::refresh_titles(tx, id, url, title)?;
    }
    save_pending(tx, id, url, &record.pending);
    Ok(())
}

/// Forget the space `id`'s watch cursor of the item at `url`, with its
/// pending updates.
pub(crate) fn forget_cursor(tx: &Write<'_>, id: &SpaceId, url: &str) {
    tx.remove(&CursorWriter::new(), &key(id, url));
    tx.remove(&PendingWriter::new(), &key(id, url));
}

/// The updates delivered from the item on the workspace's watch cursor that
/// are not acknowledged yet.
pub fn pending_updates(state: &State, id: &SpaceId, url: &str) -> Vec<Update> {
    let pending = state.get::<PendingKind>(&key(id, url));
    pending
        .map(|pending| pending.updates.clone())
        .unwrap_or_default()
}

pub(super) fn has_pending(state: &State, id: &SpaceId, url: &str, kind: UpdateKind) -> bool {
    state
        .get::<PendingKind>(&key(id, url))
        .is_some_and(|record| record.updates.iter().any(|update| update.kind == kind))
}

/// Store `updates` as the pending updates of the item on the workspace's
/// watch cursor.
pub fn save_pending(tx: &Write<'_>, id: &SpaceId, url: &str, updates: &[Update]) {
    if updates.is_empty() {
        tx.remove(&PendingWriter::new(), &key(id, url));
    } else {
        let pending = StoredPending {
            space_id: id.clone(),
            url: url.to_owned(),
            updates: updates.to_vec(),
        };
        tx.put(&PendingWriter::new(), pending);
    }
}

/// The pending updates of every item on the cursors of the spaces `ids`,
/// with their space and URL.
pub fn all_pending(state: &State, ids: &[SpaceId]) -> Vec<(SpaceId, String, Vec<Update>)> {
    let mut pending = Vec::new();
    for id in ids {
        let mut stored: Vec<_> = state
            .find::<PendingKind>(&PENDING_BY_SPACE, &Key::new(id.as_str()))
            .collect();
        stored.sort_by(|a, b| a.url.cmp(&b.url));
        for item in stored {
            pending.push((id.clone(), item.url.clone(), item.updates.clone()));
        }
    }
    pending
}
