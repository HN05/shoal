use anyhow::Result;
use rusqlite::Connection;

use super::{EventCursor, EventKind, journal_query, log_entry, read_events};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::log::{LogEntry, LogFilter};
use shoal_store::log::{self as change_log, Query, Sequence};

const BATCH: u32 = 500;

#[derive(Clone, Copy)]
pub(super) enum Journal<'a> {
    Shoal,
    Space(&'a SpaceId),
}

pub struct Shown {
    pub entries: Vec<LogEntry>,
    pub through: Sequence,
}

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
