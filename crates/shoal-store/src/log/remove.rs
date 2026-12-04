//! Retention's removal of entries from the log: a row goes, and a block is
//! written again without the entries it loses, or goes once it keeps none.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

use super::{
    Sequence,
    blocks::{self, Block, Packed},
};
use crate::Write;

/// Remove the entries `sequences` names, wherever the log keeps them. A
/// sequence number that names no entry is skipped.
pub fn remove(tx: &Write<'_>, sequences: &[Sequence]) -> Result<()> {
    Removal::plan(tx, sequences)?.apply(tx)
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
