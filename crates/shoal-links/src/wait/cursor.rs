//! An item's record on a space's watch cursor. Unacknowledged updates are
//! stored apart from what the watch saw, so reading them reads none of the
//! item's history.
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use super::records::{CursorRecord, PendingUpdates};
use shoal_forge::updates::WatchRecord;
use shoal_forge_types::updates::{SnapshotState, Update};

/// The item's record on the workspace's watch cursor, if it has one: what
/// its watch saw of the item, or updates queued from it before any watch did.
pub fn cursor_record(
    db: &rusqlite::Connection,
    id: &SpaceId,
    url: &str,
) -> Result<Option<WatchRecord>> {
    let stored: Option<(Option<SnapshotState>, Json<CursorRecord>)> = db
        .query_row(
            "SELECT state,record FROM pr_activity WHERE space_id=?1 AND url=?2",
            params![id, url],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let pending = pending_updates(db, id, url)?;
    if stored.is_none() && pending.is_empty() {
        return Ok(None);
    }
    let mut record = stored
        .map(|(state, record)| record.into_inner().with_state(state))
        .unwrap_or_default();
    record.pending = pending;
    Ok(Some(record))
}

/// The spaces whose watch cursors follow the item at `url`, each with the
/// URL its cursor names it by: any URL with the item's identity, whatever
/// its scheme or letter case, or else `url` itself.
pub fn item_cursors(db: &rusqlite::Connection, url: &str) -> Result<Vec<(SpaceId, String)>> {
    let identity = |url: &str| url.parse::<ItemRef>().ok().map(|item| item.identity());
    let wanted = identity(url);
    // LIKE matches ASCII in any case; the identities then settle each.
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let escaped = (after_scheme.chars())
        .flat_map(|c| match c {
            '%' | '_' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect::<String>();
    let rows: Vec<(SpaceId, String)> = db
        .prepare("SELECT space_id,url FROM pr_activity WHERE url LIKE ?1 ESCAPE '\\'")?
        .query_map([format!("%{escaped}")], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((rows.into_iter())
        .filter(|(_, cursor)| match &wanted {
            Some(wanted) => identity(cursor).as_ref() == Some(wanted),
            None => cursor == url,
        })
        .collect())
}

/// Store `record` as the item's record on the workspace's watch cursor.
pub fn save_cursor_record(
    db: &Write<'_>,
    id: &SpaceId,
    url: &str,
    record: &WatchRecord,
) -> Result<()> {
    db.execute(
        "INSERT INTO pr_activity(space_id,url,state,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id,url) DO UPDATE SET state=excluded.state,record=excluded.record",
        params![
            id,
            url,
            record.snapshot.state(),
            Json::<CursorRecord>::new(record.clone())
        ],
    )?;
    if let Some(title) = record.snapshot.title() {
        crate::linked::refresh_titles(db, id, url, title)?;
    }
    save_pending(db, id, url, &record.pending)
}

/// The updates delivered from the item on the workspace's watch cursor that
/// are not acknowledged yet.
pub fn pending_updates(db: &rusqlite::Connection, id: &SpaceId, url: &str) -> Result<Vec<Update>> {
    let updates: Option<Json<PendingUpdates>> = db
        .query_row(
            "SELECT updates FROM pending_updates WHERE space_id=?1 AND url=?2",
            params![id, url],
            |row| row.get(0),
        )
        .optional()?;
    Ok(updates.map(Json::into_inner).unwrap_or_default())
}

/// Store `updates` as the pending updates of the item on the workspace's
/// watch cursor.
pub fn save_pending(db: &Write<'_>, id: &SpaceId, url: &str, updates: &[Update]) -> Result<()> {
    if updates.is_empty() {
        db.execute(
            "DELETE FROM pending_updates WHERE space_id=?1 AND url=?2",
            params![id, url],
        )?;
    } else {
        db.execute(
            "INSERT INTO pending_updates(space_id,url,updates) VALUES (?1,?2,?3)
             ON CONFLICT(space_id,url) DO UPDATE SET updates=excluded.updates",
            params![id, url, Json::<PendingUpdates>::new(updates.to_vec())],
        )?;
    }
    Ok(())
}

/// The pending updates of every item on the cursors of the spaces `ids`,
/// with their space and URL.
pub fn all_pending(
    db: &rusqlite::Connection,
    ids: &[SpaceId],
) -> Result<Vec<(SpaceId, String, Vec<Update>)>> {
    let mut statement = db.prepare("SELECT url, updates FROM pending_updates WHERE space_id=?1")?;
    let mut pending = Vec::new();
    for id in ids {
        let rows = statement
            .query_map([id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Json<PendingUpdates>>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (url, updates) in rows {
            pending.push((id.clone(), url, updates.into_inner()));
        }
    }
    Ok(pending)
}
