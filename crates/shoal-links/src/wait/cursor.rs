use anyhow::Result;
use shoal_forge::updates::WatchRecord;
use shoal_forge_types::items::reference::ItemRef;
use shoal_forge_types::updates::Update;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

use super::records::{
    CursorKind, CursorWriter, PENDING_BY_SPACE, PendingKind, PendingWriter, StoredCursor,
    StoredPending, key,
};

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

/// A cursor names the item by any URL with the item's identity, whatever its
/// scheme or letter case, or else by `url` itself.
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

pub(crate) fn forget_cursor(tx: &Write<'_>, id: &SpaceId, url: &str) {
    tx.remove(&CursorWriter::new(), &key(id, url));
    tx.remove(&PendingWriter::new(), &key(id, url));
}

pub fn pending_updates(state: &State, id: &SpaceId, url: &str) -> Vec<Update> {
    let pending = state.get::<PendingKind>(&key(id, url));
    pending
        .map(|pending| pending.updates.clone())
        .unwrap_or_default()
}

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
