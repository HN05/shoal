//! The hub's record of when each machine was there. A mark shortly after a
//! span's end extends it, so a network blip or a daemon restart never
//! shows as a gap.
use rusqlite::Connection;
use shoal_store::Write;
use std::time::Duration;

use anyhow::Result;
use rusqlite::params;
use shoal_ids::member_ids::MemberId;

use shoal_protocol::time::UnixTime;

use crate::members::record;

/// How long the hub keeps a span after it ended.
pub const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The shortest absence that ends a span.
pub const SHORT_GAP: Duration = Duration::from_secs(5 * 60);

/// A time `member` was there, from `start` to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: UnixTime,
    pub end: UnixTime,
}

/// When the hub has seen `member` there: since when, none before it was,
/// and its spans of the last [`KEPT`], oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    pub since: Option<UnixTime>,
    pub spans: Vec<Span>,
}

/// Record that `member` is there at `now`: its latest span lasts until
/// `now` when it ended less than [`SHORT_GAP`] before, and a new one
/// starts otherwise.
pub fn mark(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    extend_span(tx, member, now)?;
    record::update(tx, member, |stored| {
        stored.present_since.get_or_insert(now);
    })?;
    Ok(())
}

/// Extend `member`'s last span to `now` when it ended a short gap ago, or
/// else start a new one.
fn extend_span(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    let extended = tx.execute(
        "UPDATE hub_presence SET ended_at=MAX(ended_at, ?2)
            WHERE member_id=?1 AND ended_at > ?3
              AND started_at=(SELECT MAX(started_at) FROM hub_presence WHERE member_id=?1)",
        params![member, now, now - SHORT_GAP],
    )?;
    if extended == 0 {
        tx.execute(
            "INSERT OR IGNORE INTO hub_presence(member_id, started_at, ended_at) VALUES (?1,?2,?2)",
            params![member, now],
        )?;
    }
    Ok(())
}

pub fn prune(tx: &Write<'_>, now: UnixTime) -> Result<()> {
    tx.execute("DELETE FROM hub_presence WHERE ended_at < ?1", [now - KEPT])?;
    Ok(())
}

/// When the hub has seen `member` there, with its spans that end within
/// [`KEPT`] of `now`.
pub fn history(tx: &Connection, member: &MemberId, now: UnixTime) -> Result<History> {
    Ok(History {
        since: record::stored(tx, member)?.and_then(|stored| stored.present_since),
        spans: spans(tx, member, now - KEPT)?,
    })
}

/// `member`'s spans that end at `from` or later, earliest first.
fn spans(tx: &Connection, member: &MemberId, from: UnixTime) -> Result<Vec<Span>> {
    let mut statement = tx.prepare_cached(
        "SELECT started_at, ended_at FROM hub_presence
            WHERE member_id=?1 AND ended_at >= ?2 ORDER BY started_at",
    )?;
    let spans = statement.query_map(params![member, from], |row| {
        Ok(Span {
            start: row.get(0)?,
            end: row.get(1)?,
        })
    })?;
    Ok(spans.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
