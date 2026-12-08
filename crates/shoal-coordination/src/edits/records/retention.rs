//! The expiry of edits, whose rules `docs/design/coordination.md` states
//! under Expiry: an entry stays while a thread or a post keeps one of its
//! edits, and otherwise goes as checkpoints expire and when this machine
//! forgets its space.
use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::{Write, log};

use super::{index, index::Indexed, numbering, states};
use crate::time::UnixTime;

/// How many entries one write of expiry removes, so other writes run
/// between batches.
pub const BATCH: u32 = 200;

/// Remove a batch of the entries of the repository `repository` made
/// before `before` that nothing keeps, as checkpoints expire; whether
/// any are left.
pub fn expire(tx: &Write<'_>, repository: &RepositoryId, before: UnixTime) -> Result<bool> {
    let expired = index::unkept_before(&tx.state(), repository, before, BATCH);
    let full = expired.len() as u32 == BATCH;
    remove(tx, &expired)?;
    Ok(full)
}

/// Remove the entries of the space `id` that nothing keeps, and its
/// numbering once it has no entry left, once this machine keeps no record
/// of the space.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    remove(tx, &index::unkept_of_space(&tx.state(), id))?;
    if !index::has_entries(&tx.state(), id) {
        numbering::forget(tx, id);
    }
    Ok(())
}

/// Remove `entries` from the log, with their index rows and their edits'
/// state records.
fn remove(tx: &Write<'_>, entries: &[Indexed]) -> Result<()> {
    let sequences: Vec<_> = entries.iter().map(|entry| entry.sequence).collect();
    log::remove(tx, &sequences)?;
    for entry in entries {
        states::delete_of(tx, entry);
        index::delete(tx, entry);
    }
    Ok(())
}
