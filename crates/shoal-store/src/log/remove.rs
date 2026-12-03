//! Retention's removal of entries from the log: a row goes, and a block is
//! written again without the entries it loses, or goes once it keeps none.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use super::{Sequence, blocks};
use crate::Write;

/// Remove the entries `sequences` names, wherever the log keeps them. A
/// sequence number that names no entry is skipped.
pub fn remove(tx: &Write<'_>, sequences: &[Sequence]) -> Result<()> {
    let mut delete = tx.prepare_cached("DELETE FROM log WHERE sequence=?1")?;
    let mut packed = BTreeMap::new();
    for sequence in sequences {
        if delete.execute([sequence])? > 0 {
            continue;
        }
        for block in blocks::covering(tx, *sequence)? {
            packed.entry(block.id).or_insert(block);
        }
    }
    let removed: BTreeSet<Sequence> = sequences.iter().copied().collect();
    for block in packed.values() {
        let entries = block.unpack(tx)?;
        let held = entries.len();
        let kept: Vec<_> = (entries.into_iter())
            .filter(|entry| !removed.contains(&entry.sequence))
            .collect();
        if kept.len() < held {
            blocks::rewrite(tx, block, &kept)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
