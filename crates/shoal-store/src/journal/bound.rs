//! The safety bound on a space's high-volume events: agent turn states,
//! progress changes and forge activity. Normal use never reaches it, so a
//! space that does is an error the user hears of, and retention drops the
//! oldest of the kind past it. An item's closing, merging and reopening
//! stay whatever the bound.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{EventKind, SpaceEvent};

use super::{JournalRecord, pruning};
use crate::log::{self, EntryClass, Query, Sequence};
use crate::{Key, State, Write};

crate::stored_record! {
    /// A space whose journal reached the bound, by the space.
    pub(crate) ReachedKind(StoredReached) kind journal_bounds {
        fn key(reached: &StoredReached) -> Key {
            Key::new(reached.space_id.as_str())
        }

        fn space(reached: &StoredReached) -> Option<SpaceId> {
            Some(reached.space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = ReachedWriter;
    samples = tests::reached();
}

/// A space whose journal reached the bound, the kind of event it passed it
/// in, and whether its user heard of it.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredReached {
    space_id: SpaceId,
    kind: BoundedKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    alerted: bool,
}

/// The most events of each high-volume kind a space keeps.
pub const BOUND: i64 = 100_000;

/// A kind of event the bound applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoundedKind {
    AgentState,
    ProgressChanged,
    ItemActivity,
}

impl BoundedKind {
    const ALL: [Self; 3] = [Self::AgentState, Self::ProgressChanged, Self::ItemActivity];

    fn event_kind(self) -> EventKind {
        match self {
            Self::AgentState => EventKind::AgentState,
            Self::ProgressChanged => EventKind::ProgressChanged,
            Self::ItemActivity => EventKind::ItemActivity,
        }
    }
}

impl std::fmt::Display for BoundedKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.event_kind().fmt(f)
    }
}

/// The events of one kind of a space past the bound, which retention
/// drops: its oldest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastBound {
    pub space: SpaceId,
    pub kind: BoundedKind,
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
    pub kind: BoundedKind,
}

/// Remove the events of `past`, a batch of those [`past_bound`] found, and
/// record that its space reached the bound, unless it had, in the same
/// write: the user then hears of it even when the daemon stops before it
/// alerts them.
pub fn drop_past(tx: &Write<'_>, past: &PastBound) -> Result<()> {
    log::remove(tx, &past.dropped)?;
    pruning::mark_pruned(tx, past.dropped.iter().copied().max())?;
    let key = Key::new(past.space.as_str());
    if tx.state().get::<ReachedKind>(&key).is_none() {
        let reached = StoredReached {
            space_id: past.space.clone(),
            kind: past.kind,
            alerted: false,
        };
        tx.put(&ReachedWriter::new(), reached);
    }
    Ok(())
}

/// The spaces that reached the bound whose user has not heard of it yet,
/// by space.
pub fn unalerted(state: &State) -> Vec<Reached> {
    (state.all::<ReachedKind>())
        .filter(|reached| !reached.alerted)
        .map(|reached| Reached {
            space: reached.space_id.clone(),
            kind: reached.kind,
        })
        .collect()
}

/// Record that the user heard that the space `id` reached the bound.
pub fn mark_alerted(tx: &Write<'_>, id: &SpaceId) {
    let state = tx.state();
    if let Some(reached) = state.get::<ReachedKind>(&Key::new(id.as_str())) {
        let alerted = StoredReached {
            alerted: true,
            ..reached.clone()
        };
        tx.put(&ReachedWriter::new(), alerted);
    }
}

/// Forget that the space `id` reached the bound, as its events go.
pub(super) fn forget_reached(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&ReachedWriter::new(), &Key::new(id.as_str()));
}

/// The spaces and kinds whose events, counted by the log's headers, pass
/// `bound`. The count takes an item's closing, merging and reopening too,
/// which [`oldest_past`] leaves out.
fn over(db: &Connection, bound: i64) -> Result<Vec<(SpaceId, BoundedKind)>> {
    let kinds = serde_json::Value::from(BoundedKind::ALL.map(|kind| kind.event_kind().as_str()));
    let kinds = kinds.to_string();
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
        let kind = BoundedKind::ALL
            .into_iter()
            .find(|bounded| bounded.event_kind().as_str() == kind);
        over.extend(kind.map(|kind| (space, kind)));
    }
    Ok(over)
}

/// The oldest events of `kind` of the space `space` past `bound`, which
/// leave out an item's closing, merging and reopening.
fn oldest_past(
    db: &Connection,
    space: &SpaceId,
    kind: BoundedKind,
    bound: i64,
) -> Result<Vec<Sequence>> {
    let all = Query {
        space: Some(space.clone()),
        class: Some(EntryClass::Journal),
        kinds: Some(vec![kind.event_kind().as_str().to_owned()]),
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
