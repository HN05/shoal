use anyhow::{Context, Result};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::EventDetails;
use shoal_protocol::time::UnixTime;

use crate::journal::JournalRecord;
use crate::journal::retention::{self, Deletion};
use crate::log::{self, EntryClass, Sequence};

#[derive(Debug, Clone)]
pub struct Journaled {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub space: Option<SpaceId>,
    pub kind: String,
    pub record: JournalRecord,
}

impl Journaled {
    /// None for a file's or Shoal's.
    pub fn space_event(&self) -> Option<&EventDetails> {
        match &self.record {
            JournalRecord::Space(details) => Some(details),
            _ => None,
        }
    }
}

/// Oldest first.
pub fn entries(db: &Connection) -> Result<Vec<Journaled>> {
    let all = log::Query {
        class: Some(EntryClass::Journal),
        ..log::Query::after(Sequence::START, u32::MAX)
    };
    (log::entries(db, &all)?.into_iter())
        .map(|entry| {
            let header = entry.header;
            let body = (entry.body).context("a journal entry without a body")?;
            Ok(Journaled {
                sequence: header.sequence,
                at: header.at,
                space: header.space,
                kind: header.kind.unwrap_or_default(),
                record: body.decode()?,
            })
        })
        .collect()
}

/// Oldest first.
pub fn space_events(db: &Connection, id: &SpaceId) -> Result<Vec<EventDetails>> {
    let entries = entries(db)?.into_iter();
    let of_space = entries.filter(|entry| entry.space.as_ref() == Some(id));
    Ok(of_space
        .filter_map(|entry| entry.space_event().cloned())
        .collect())
}

/// Oldest first.
pub fn records(db: &Connection, id: &SpaceId) -> Result<Vec<(String, serde_json::Value)>> {
    let entries = entries(db)?.into_iter();
    entries
        .filter(|entry| entry.space.as_ref() == Some(id))
        .map(|entry| Ok((entry.kind, serde_json::to_value(&entry.record)?)))
        .collect()
}

/// Oldest first.
pub fn kinds(db: &Connection, id: &SpaceId) -> Result<Vec<String>> {
    let entries = entries(db)?.into_iter();
    Ok(entries
        .filter(|entry| entry.space.as_ref() == Some(id))
        .map(|entry| entry.kind)
        .collect())
}

pub fn record_deletion(tx: &crate::Write<'_>, id: &str, repository: Option<&str>, at: UnixTime) {
    retention::record(
        tx,
        Deletion {
            space_id: id.into(),
            repository_id: repository.map(Into::into),
            removed_at: at,
        },
    );
}

pub fn retime_deletion(tx: &crate::Write<'_>, id: &SpaceId, at: UnixTime) -> Result<()> {
    let state = tx.state();
    let deleted = retention::deletion(&state, id).context("missing journal deletion")?;
    record_deletion(
        tx,
        id.as_str(),
        deleted.repository_id.as_ref().map(|repo| repo.as_str()),
        at,
    );
    Ok(())
}

/// For a test of what reads by time find.
pub fn retime_newest(db: &Connection, at: UnixTime) -> Result<()> {
    db.execute(
        "UPDATE log SET at=?1 WHERE sequence=(SELECT MAX(sequence) FROM log)",
        [at],
    )?;
    Ok(())
}

/// Forgets every event the journal keeps, so a test reads only those it
/// records.
pub fn clear(db: &Connection) -> Result<()> {
    db.execute("DELETE FROM log WHERE class='journal'", [])?;
    db.execute("DELETE FROM log_blocks WHERE class='journal'", [])?;
    Ok(())
}
