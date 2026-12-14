//! Retention's removal of entries from the log: a row goes, and a block is
//! written again without the entries it loses, or goes once it keeps none.
//! A removal of many entries goes in batches, each in a write of its own,
//! so other writes run between them.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::{
    EntryClass, Sequence,
    blocks::{self, Block, Packed},
};
use crate::Write;

// A block alone can hold several MiB.
const BLOCKS_PER_WRITE: u32 = 4;

/// Remove the entries `sequences` names, wherever the log keeps them. A
/// sequence number that names no entry is skipped.
pub fn remove(tx: &Write<'_>, sequences: &[Sequence]) -> Result<()> {
    Removal::plan(tx, sequences)?.apply(tx)
}

/// Remove up to `limit` rows and up to `limit` blocks of the entries of
/// `class` of the space `space`, or of no space without one, that were
/// appended before `until`, or whenever without it. A block that keeps
/// later entries too is written again with them. Returns the last
/// sequence number it removed; none once nothing is left to remove.
pub fn remove_stream(
    tx: &Write<'_>,
    space: Option<&SpaceId>,
    class: EntryClass,
    until: Option<UnixTime>,
    limit: u32,
) -> Result<Option<Sequence>> {
    let stream = Stream {
        space,
        class,
        until: until.unwrap_or(UnixTime::from_seconds(i64::MAX)),
        limit,
    };
    let removal = Removal::of_stream(tx, &stream)?;
    let last = removal.last();
    removal.apply(tx)?;
    Ok(last)
}

/// The entries a batch of [`remove_stream`] takes: those of `class` of the
/// space `space` appended before `until`, at most `limit` rows and `limit`
/// blocks of them.
struct Stream<'a> {
    space: Option<&'a SpaceId>,
    class: EntryClass,
    until: UnixTime,
    limit: u32,
}

impl Stream<'_> {
    fn rows(&self, db: &Connection) -> Result<Vec<Sequence>> {
        let mut statement = db.prepare_cached(
            "SELECT sequence FROM log WHERE space IS ?1 AND class=?2 AND at<?3
                ORDER BY sequence LIMIT ?4",
        )?;
        let selected = params![self.space, self.class, self.until, self.limit];
        let rows = statement.query_map(selected, |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn block_headers(&self, db: &Connection) -> Result<Vec<(i64, Sequence, UnixTime)>> {
        let mut statement = db.prepare_cached(
            "SELECT id,last_sequence,last_at FROM log_blocks
                WHERE space IS ?1 AND class=?2 AND first_at<?3
                ORDER BY last_sequence LIMIT ?4",
        )?;
        let limit = self.limit.min(BLOCKS_PER_WRITE);
        let selected = params![self.space, self.class, self.until, limit];
        let headers =
            statement.query_map(selected, |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(headers.collect::<rusqlite::Result<_>>()?)
    }
}

/// What removing some entries changes, read before anything changes.
struct Removal {
    /// The entries rows keep.
    rows: Vec<Sequence>,
    whole_blocks: Vec<i64>,
    /// Each block that loses entries, with those it keeps.
    blocks: Vec<(Block, Vec<Packed>)>,
    /// The last entry it removes from a block.
    last_in_blocks: Option<Sequence>,
}

impl Removal {
    /// What removing `sequences` changes in `db`.
    fn plan(db: &Connection, sequences: &[Sequence]) -> Result<Self> {
        let mut rows = Vec::new();
        let mut covering = BTreeMap::new();
        for &sequence in sequences {
            if is_row(db, sequence)? {
                rows.push(sequence);
                continue;
            }
            for block in blocks::covering(db, sequence)? {
                covering.entry(block.id).or_insert(block);
            }
        }
        let removed: BTreeSet<Sequence> = sequences.iter().copied().collect();
        let mut blocks = Vec::new();
        let mut last_in_blocks = None;
        for block in covering.into_values() {
            let held = block.unpack(db)?;
            let lost = (held.iter().map(|entry| entry.sequence)).filter(|s| removed.contains(s));
            last_in_blocks = last_in_blocks.max(lost.max());
            if let Some(kept) = kept(held, &removed) {
                blocks.push((block, kept));
            }
        }
        Ok(Self {
            rows,
            whole_blocks: Vec::new(),
            blocks,
            last_in_blocks,
        })
    }

    /// What removing a batch of `stream`'s entries changes in `db`.
    fn of_stream(db: &Connection, stream: &Stream<'_>) -> Result<Self> {
        let rows = stream.rows(db)?;
        let mut whole_blocks = Vec::new();
        let mut blocks = Vec::new();
        let mut last_in_blocks = None;
        for (id, last, last_at) in stream.block_headers(db)? {
            if last_at < stream.until {
                whole_blocks.push(id);
                last_in_blocks = last_in_blocks.max(Some(last));
                continue;
            }
            let block = blocks::load(db, id)?;
            let (gone, kept): (Vec<Packed>, Vec<Packed>) =
                (block.unpack(db)?.into_iter()).partition(|entry| entry.at < stream.until);
            last_in_blocks = last_in_blocks.max(gone.iter().map(|entry| entry.sequence).max());
            blocks.push((block, kept));
        }
        Ok(Self {
            rows,
            whole_blocks,
            blocks,
            last_in_blocks,
        })
    }

    /// The last entry the removal takes, in a row or a block; none when it
    /// takes none.
    fn last(&self) -> Option<Sequence> {
        self.rows.iter().copied().max().max(self.last_in_blocks)
    }

    fn apply(self, tx: &Write<'_>) -> Result<()> {
        for sequence in self.rows {
            delete_row(tx, sequence)?;
        }
        for id in self.whole_blocks {
            blocks::delete(tx, id)?;
        }
        for (block, kept) in &self.blocks {
            blocks::rewrite(tx, block, kept)?;
        }
        Ok(())
    }
}

/// The entries of a block, `held`, that it keeps once `removed` go; none
/// when it loses none of them.
fn kept(held: Vec<Packed>, removed: &BTreeSet<Sequence>) -> Option<Vec<Packed>> {
    let count = held.len();
    let kept: Vec<_> = (held.into_iter())
        .filter(|entry| !removed.contains(&entry.sequence))
        .collect();
    (kept.len() < count).then_some(kept)
}

/// Whether a row keeps entry `sequence`.
fn is_row(db: &Connection, sequence: Sequence) -> Result<bool> {
    let row = (db.prepare_cached("SELECT 1 FROM log WHERE sequence=?1")?)
        .query_row([sequence], |_| Ok(()))
        .optional()?;
    Ok(row.is_some())
}

fn delete_row(tx: &Write<'_>, sequence: Sequence) -> Result<()> {
    tx.prepare_cached("DELETE FROM log WHERE sequence=?1")?
        .execute([sequence])?;
    Ok(())
}

#[cfg(test)]
mod tests;
