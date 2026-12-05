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

/// Remove `sequences`, a batch of the events [`past_bound`] found.
pub fn drop_past(tx: &Write<'_>, sequences: &[Sequence]) -> Result<()> {
    log::remove(tx, sequences)?;
    pruning::mark_pruned(tx, sequences.iter().copied().max())?;
    Ok(())
}

/// Record that the space `id` reached the bound; whether it had not before,
/// so that the user hears of it once.
pub fn mark_reached(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO journal_bounds(space_id) VALUES (?1)",
        [id],
    )?;
    Ok(inserted > 0)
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
