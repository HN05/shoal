use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::daemon::Records;

/// A pooled start's claim that a crash cut off before its launch was queued
/// records the space again, and its removal takes what the change would record.
pub(crate) fn ensure_staying(state: &State, records: &dyn Records, id: &SpaceId) -> Result<()> {
    ensure!(
        !records.pool().claimed_space_unsettled(state, id),
        "the space's pooled start is being recorded again after a crash; try again once it is recorded"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
