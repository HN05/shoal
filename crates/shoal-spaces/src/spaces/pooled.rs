//! The guard on a space its pooled start's claim may replace: one a crash
//! cut off before its launch was queued, which the claim records again.
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::daemon::Records;

/// Refuse a change to the space `id` while the claim of its pooled start may
/// remove it: a recording run again replaces the space, and its removal
/// takes what the change would record.
pub(crate) fn ensure_staying(state: &State, records: &dyn Records, id: &SpaceId) -> Result<()> {
    ensure!(
        !records.pool().claimed_space_unsettled(state, id),
        "the space's pooled start is being recorded again after a crash; try again once it is recorded"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
