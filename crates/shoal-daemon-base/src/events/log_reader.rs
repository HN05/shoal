//! The reader a space's log and Shoal's share: the newest entries a log
//! shows, read back from the journal a batch at a time.
use anyhow::Result;
use rusqlite::Connection;

use super::{EventCursor, EventKind, journal_query, log_entry, read_events};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::{LogEntry, LogFilter};
use shoal_store::log::{self as change_log, Query, Sequence};

/// How many journal entries a read of a log takes at a time.
const BATCH: u32 = 500;

/// The journal entries a log reads.
#[derive(Clone, Copy)]
pub(super) enum Journal<'a> {
    /// Every space's entries and Shoal's own, which Shoal's log reads.
    Shoal,
    /// The entries of one space.
    Space(&'a SpaceId),
}

/// The entries a log shows, as of the last entry of the change log its
/// read saw: what the store recorded after it, of any class, is in no
/// entry.
pub struct Shown {
    pub entries: Vec<LogEntry>,
    pub through: Sequence,
}

/// The newest `limit` events of `journal` that `filter` shows, oldest
/// first, as of the change log's last entry.
pub(super) fn newest_shown(
    tx: &Connection,
    journal: Journal<'_>,
    filter: LogFilter,
    limit: u32,
) -> Result<Shown> {
    let through = change_log::last_sequence(tx)?;
    let entries = newest_entries(tx, journal, filter, limit)?;
    Ok(Shown { entries, through })
}

/// The newest `limit` events of `journal` that `filter` shows, oldest
/// first.
fn newest_entries(
    tx: &Connection,
    journal: Journal<'_>,
    filter: LogFilter,
    limit: u32,
) -> Result<Vec<LogEntry>> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut shown = Vec::new();
    let mut before = None;
    while shown.len() < limit {
        let batch = batch_before(tx, journal, before, filter)?;
        let Some(oldest) = batch.last() else {
            break;
        };
        before = Some(oldest.id());
        for entry in batch {
            if shown.len() < limit && shows(tx, &entry, filter)? {
                shown.push(entry);
            }
        }
    }
    shown.reverse();
    Ok(shown)
}

/// Up to [`BATCH`] events of `journal` before `before`, newest first, of
/// the kinds `filter` may show.
fn batch_before(
    tx: &Connection,
    journal: Journal<'_>,
    before: Option<EventCursor>,
    filter: LogFilter,
) -> Result<Vec<LogEntry>> {
    let space = match journal {
        Journal::Shoal => None,
        Journal::Space(id) => Some(id),
    };
    let query = Query {
        before: before.map(|cursor| Sequence::new(cursor.id())),
        kinds: (filter.kinds()).map(|kinds| kinds.into_iter().map(str::to_owned).collect()),
        ..super::journal_query(space, None, Query::newest(BATCH))
    };
    Ok(read_events(tx, &query)?
        .into_iter()
        .filter_map(log_entry)
        .collect())
}

/// Whether `filter` shows `entry`. A workspace's creation after its removal
/// is the reopening its restore records, so only every event shows it.
fn shows(tx: &Connection, entry: &LogEntry, filter: LogFilter) -> Result<bool> {
    if filter == LogFilter::All {
        return Ok(true);
    }
    let LogEntry::Event(event) = entry else {
        return Ok(entry.is_entry());
    };
    if event.details.kind() != EventKind::Created {
        return Ok(entry.is_entry());
    }
    let removed = Query {
        before: Some(Sequence::new(event.id.id())),
        ..journal_query(
            Some(&event.details.space_id),
            Some(&[EventKind::Removed]),
            Query::newest(1),
        )
    };
    Ok(change_log::headers(tx, &removed)?.is_empty())
}
