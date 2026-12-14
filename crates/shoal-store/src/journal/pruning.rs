//! Removing the events retention no longer keeps from the log, a batch in
//! each write. Each removal first records the highest sequence number it
//! removes as the journal's forgotten entry, which followers read as a gap.
use crate::Write;
use crate::log::{self, EntryClass, Sequence};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

/// The most individual rows one write of retention removes.
pub const BATCH: u32 = 200;

pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    let removed = log::remove_stream(tx, Some(id), EntryClass::Journal, None, BATCH)?;
    mark_pruned(tx, removed)
}

/// Remove a batch of Shoal's own events recorded before `time`; whether
/// it removed any.
pub fn forget_shoal_before(tx: &Write<'_>, time: UnixTime) -> Result<bool> {
    let removed = log::remove_stream(tx, None, EntryClass::Journal, Some(time), BATCH)?;
    mark_pruned(tx, removed)
}

/// Record `removed`, the last entry a removal took, as the journal's
/// forgotten entry; whether it took one.
pub(super) fn mark_pruned(tx: &Write<'_>, removed: Option<Sequence>) -> Result<bool> {
    let Some(last) = removed else {
        return Ok(false);
    };
    log::mark_forgotten(tx, EntryClass::Journal, last)?;
    Ok(true)
}

#[cfg(test)]
mod tests;
