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
    let until = until.unwrap_or(UnixTime::from_seconds(i64::MAX));
    let rows: Vec<Sequence> = {
        let mut statement = tx.prepare_cached(
            "SELECT sequence FROM log WHERE space IS ?1 AND class=?2 AND at<?3
                ORDER BY sequence LIMIT ?4",
        )?;
        let rows = statement.query_map(params![space, class, until, limit], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut last = rows.iter().copied().max();
    for &sequence in &rows {
        delete_row(tx, sequence)?;
    }
    let ids: Vec<i64> = {
        let mut statement = tx.prepare_cached(
            "SELECT id FROM log_blocks WHERE space IS ?1 AND class=?2 AND first_at<?3
                ORDER BY first_sequence LIMIT ?4",
        )?;
        let ids = statement.query_map(params![space, class, until, limit], |row| row.get(0))?;
        ids.collect::<rusqlite::Result<_>>()?
    };
    for id in ids {
        let block = blocks::load(tx, id)?;
        let (gone, kept): (Vec<Packed>, Vec<Packed>) =
            (block.unpack(tx)?.into_iter()).partition(|entry| entry.at < until);
        last = last.max(gone.iter().map(|entry| entry.sequence).max());
        blocks::rewrite(tx, &block, &kept)?;
    }
    Ok(last)
}

/// What removing some entries changes, read before anything changes.
struct Removal {
    /// The entries rows keep.
    rows: Vec<Sequence>,
    /// Each block that loses entries, with those it keeps.
    blocks: Vec<(Block, Vec<Packed>)>,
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
        for block in covering.into_values() {
            if let Some(kept) = kept(block.unpack(db)?, &removed) {
                blocks.push((block, kept));
            }
        }
        Ok(Self { rows, blocks })
    }

    fn apply(self, tx: &Write<'_>) -> Result<()> {
        for sequence in self.rows {
            delete_row(tx, sequence)?;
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
