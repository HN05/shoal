//! The reader a space's log and Shoal's share: the newest entries a log
//! shows, read back from the journal a batch at a time.
use anyhow::Result;
use rusqlite::{Params, Transaction, params};

use super::{EventCursor, EventKind, STORED, Stored, log_entry};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::{LogEntry, LogFilter};

/// How many journal rows a read of a log takes at a time.
const BATCH: u32 = 500;

/// The journal rows a log reads.
#[derive(Clone, Copy)]
pub(super) enum Journal<'a> {
    /// Every space's rows and Shoal's own, which Shoal's log reads.
    Shoal,
    /// The rows of one space.
    Space(&'a SpaceId),
}

/// The newest `limit` events of `journal` that `filter` shows, oldest
/// first.
pub(super) fn newest_shown(
    tx: &Transaction<'_>,
    journal: Journal<'_>,
    filter: LogFilter,
    limit: u32,
) -> Result<Vec<LogEntry>> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut shown = Vec::new();
    let mut before = EventCursor::new(i64::MAX);
    while shown.len() < limit {
        let batch = batch_before(tx, journal, before, filter)?;
        let Some(oldest) = batch.last() else {
            break;
        };
        before = oldest.id();
        for entry in batch {
            if shown.len() < limit && shows(tx, &entry, filter)? {
                shown.push(entry);
            }
        }
    }
    shown.reverse();
    Ok(shown)
}

/// Up to [`BATCH`] events of `journal` before `before`, newest first,
/// leaving out for [`LogFilter::Entries`] the frequent events it never
/// shows.
fn batch_before(
    tx: &Transaction<'_>,
    journal: Journal<'_>,
    before: EventCursor,
    filter: LogFilter,
) -> Result<Vec<LogEntry>> {
    let bulk = filter == LogFilter::All;
    match journal {
        Journal::Shoal => newest_rows(
            tx,
            &format!(
                "SELECT {STORED} FROM space_events
                 WHERE id<?1 AND (?2 OR NOT bulk) ORDER BY id DESC LIMIT ?3"
            ),
            params![before, bulk, BATCH],
        ),
        // Two halves merge in ID order along `space_events_space`, which
        // orders a space's rows by `bulk` before their ID.
        Journal::Space(id) => newest_rows(
            tx,
            &format!(
                "SELECT {STORED} FROM space_events WHERE space_id=?4 AND bulk=0 AND id<?1
                 UNION ALL
                 SELECT {STORED} FROM space_events WHERE space_id=?4 AND bulk=1 AND id<?1 AND ?2
                 ORDER BY id DESC LIMIT ?3"
            ),
            params![before, bulk, BATCH, id],
        ),
    }
}

/// The log entries of the rows `sql` selects with `params`.
fn newest_rows(tx: &Transaction<'_>, sql: &str, params: impl Params) -> Result<Vec<LogEntry>> {
    let mut statement = tx.prepare(sql)?;
    let rows = statement.query_map(params, Stored::read)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.extend(log_entry(row?.decode()?));
    }
    Ok(entries)
}

/// Whether `filter` shows `entry`. A workspace's creation after its removal
/// is the reopening its restore records, so only every event shows it.
fn shows(tx: &Transaction<'_>, entry: &LogEntry, filter: LogFilter) -> Result<bool> {
    if filter == LogFilter::All {
        return Ok(true);
    }
    let LogEntry::Event(event) = entry else {
        return Ok(entry.is_entry());
    };
    if event.details.kind() != EventKind::Created {
        return Ok(entry.is_entry());
    }
    let reopened: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM space_events
             WHERE space_id=?1 AND id<?2 AND kind=?3)",
        params![event.details.space_id, event.id, EventKind::Removed],
        |row| row.get(0),
    )?;
    Ok(!reopened)
}
