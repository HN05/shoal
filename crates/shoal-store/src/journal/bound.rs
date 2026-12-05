//! The safety bound on a space's high-volume events: agent turn states,
//! progress changes and forge activity. Normal use never reaches it, so a
//! space that does is an error the user hears of, and retention drops the
//! oldest of the kind past it. An item's closing, merging and reopening
//! stay whatever the bound.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{EventKind, SpaceEvent};

use super::{JournalRecord, pruning};
use crate::Write;
use crate::log::{self, EntryClass, Query, Sequence};

/// The most events of each high-volume kind a space keeps.
pub const BOUND: i64 = 100_000;

/// The kinds the bound applies to.
const BOUNDED: [EventKind; 3] = [
    EventKind::AgentState,
    EventKind::ProgressChanged,
    EventKind::ItemActivity,
];

/// The events of one kind of a space past the bound, which retention
/// drops: its oldest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastBound {
    pub space: SpaceId,
    pub kind: EventKind,
    pub dropped: Vec<Sequence>,
}

impl PastBound {
    /// The events in batches of at most `size`, each of which one write
    /// drops.
    pub fn batches(self, size: usize) -> Vec<Self> {
        (self.dropped.chunks(size.max(1)))
            .map(|chunk| Self {
                space: self.space.clone(),
                kind: self.kind,
                dropped: chunk.to_vec(),
            })
            .collect()
    }
}

/// Each space's events past `bound`, by kind, read from the log's
/// headers, and from the bodies of forge activity, which tell an item's
/// closing, merging and reopening apart. The daemon passes [`BOUND`].
pub fn past_bound(db: &Connection, bound: i64) -> Result<Vec<PastBound>> {
    let mut past = Vec::new();
    for (space, kind) in over(db, bound)? {
        let dropped = oldest_past(db, &space, kind, bound)?;
        if !dropped.is_empty() {
            past.push(PastBound {
                space,
                kind,
                dropped,
            });
        }
    }
    Ok(past)
}

/// A space whose journal reached the bound, with the kind of event it
/// passed it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub space: SpaceId,
    pub kind: EventKind,
}

/// Remove the events of `past`, a batch of those [`past_bound`] found, and
/// record that its space reached the bound, unless it had, in the same
/// write: the user then hears of it even when the daemon stops before it
/// alerts them.
pub fn drop_past(tx: &Write<'_>, past: &PastBound) -> Result<()> {
    log::remove(tx, &past.dropped)?;
    pruning::mark_pruned(tx, past.dropped.iter().copied().max())?;
    tx.execute(
        "INSERT OR IGNORE INTO journal_bounds(space_id,kind,alerted) VALUES (?1,?2,0)",
        params![past.space, past.kind],
    )?;
    Ok(())
}

/// The spaces that reached the bound whose user has not heard of it yet.
pub fn unalerted(db: &Connection) -> Result<Vec<Reached>> {
    let mut statement =
        db.prepare("SELECT space_id,kind FROM journal_bounds WHERE alerted=0 ORDER BY space_id")?;
    let rows = statement.query_map([], |row| {
        Ok(Reached {
            space: row.get(0)?,
            kind: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record that the user heard that the space `id` reached the bound.
pub fn mark_alerted(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute(
        "UPDATE journal_bounds SET alerted=1 WHERE space_id=?1",
        [id],
    )?;
    Ok(())
}

/// Forget that the space `id` reached the bound, as its events go.
pub(super) fn forget_reached(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM journal_bounds WHERE space_id=?1", [id])?;
    Ok(())
}

/// The spaces and kinds whose events, counted by the log's headers, pass
/// `bound`. The count takes an item's closing, merging and reopening too,
/// which [`oldest_past`] leaves out.
fn over(db: &Connection, bound: i64) -> Result<Vec<(SpaceId, EventKind)>> {
    let kinds = serde_json::Value::from(BOUNDED.map(|kind| kind.as_str())).to_string();
    let mut statement = db.prepare(
        "SELECT space, kind FROM (
            SELECT space, kind, COUNT(*) AS entries FROM log
                WHERE class='journal' AND space IS NOT NULL
                    AND kind IN (SELECT value FROM json_each(?1))
                GROUP BY space, kind
            UNION ALL
            SELECT log_blocks.space, log_block_kinds.kind, SUM(log_block_kinds.entries)
                FROM log_blocks JOIN log_block_kinds ON log_block_kinds.block=log_blocks.id
                WHERE log_blocks.class='journal' AND log_blocks.space IS NOT NULL
                    AND log_block_kinds.kind IN (SELECT value FROM json_each(?1))
                GROUP BY log_blocks.space, log_block_kinds.kind)
        GROUP BY space, kind HAVING SUM(entries) > ?2",
    )?;
    let rows = statement.query_map(params![kinds, bound], |row| {
        Ok((row.get::<_, SpaceId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut over = Vec::new();
    for row in rows {
        let (space, kind) = row?;
        let kind = BOUNDED.into_iter().find(|bounded| bounded.as_str() == kind);
        over.extend(kind.map(|kind| (space, kind)));
    }
    Ok(over)
}

/// The oldest events of `kind` of the space `space` past `bound`, which
/// leave out an item's closing, merging and reopening.
fn oldest_past(
    db: &Connection,
    space: &SpaceId,
    kind: EventKind,
    bound: i64,
) -> Result<Vec<Sequence>> {
    let all = Query {
        space: Some(space.clone()),
        class: Some(EntryClass::Journal),
        kinds: Some(vec![kind.as_str().to_owned()]),
        ..Query::after(Sequence::START, u32::MAX)
    };
    let mut droppable = Vec::new();
    for entry in log::entries(db, &all)? {
        let sequence = entry.header.sequence;
        let body = (entry.body).with_context(|| format!("journal event {sequence} has no body"))?;
        if is_droppable(&body.decode()?) {
            droppable.push(sequence);
        }
    }
    let past = droppable.len().saturating_sub(usize::try_from(bound)?);
    droppable.truncate(past);
    Ok(droppable)
}

/// Whether the bound may drop `record`: every event of a bounded kind but
/// an item's closing, merging and reopening.
fn is_droppable(record: &JournalRecord) -> bool {
    match record {
        JournalRecord::Space(details) => match &details.event {
            SpaceEvent::ItemActivity { .. } => details.event.is_bulk(),
            _ => true,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests;
