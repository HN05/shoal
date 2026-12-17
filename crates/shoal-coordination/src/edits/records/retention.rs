use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::{Write, log};

use super::{index, index::Indexed, numbering, states};
use crate::time::UnixTime;

/// Other writes run between batches.
pub const BATCH: u32 = 200;

pub fn expire(tx: &Write<'_>, repository: &RepositoryId, before: UnixTime) -> Result<bool> {
    let expired = index::unkept_before(&tx.state(), repository, before, BATCH);
    let full = expired.len() as u32 == BATCH;
    remove(tx, &expired)?;
    Ok(full)
}

pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    remove(tx, &index::unkept_of_space(&tx.state(), id))?;
    if !index::has_entries(&tx.state(), id) {
        numbering::forget(tx, id);
    }
    Ok(())
}

fn remove(tx: &Write<'_>, entries: &[Indexed]) -> Result<()> {
    let sequences: Vec<_> = entries.iter().map(|entry| entry.sequence).collect();
    log::remove(tx, &sequences)?;
    for entry in entries {
        states::delete_of(tx, entry);
        index::delete(tx, entry);
    }
    Ok(())
}
