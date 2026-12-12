//! Removing the events retention no longer keeps from the log, a batch in
//! each write. Each removal first records the highest sequence number it
//! removes as the journal's forgotten entry, which followers read as a gap.
use crate::log::{self, EntryClass, Sequence};
use crate::{Read, Write};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

/// The most rows, and the most blocks, one write of retention removes.
pub const BATCH: u32 = 200;

/// The spaces whose events the log keeps that are gone, without a removal
/// record or attached files that have not expired.
pub fn gone_spaces(db: &Read<'_>) -> Result<Vec<SpaceId>> {
    let gone = "space IS NOT NULL AND class='journal'";
    let mut statement = db.prepare(&format!(
        "SELECT space FROM log WHERE {gone} UNION SELECT space FROM log_blocks WHERE {gone}"
    ))?;
    let spaces = statement.query_map([], |row| row.get::<_, SpaceId>(0))?;
    let spaces = spaces.collect::<rusqlite::Result<Vec<_>>>()?;
    let now = UnixTime::now();
    let files_kept = |space: &SpaceId| {
        crate::space_files::removed_files(db.state(), space)
            .is_some_and(|removed| removed.expires_at > now)
    };
    Ok((spaces.into_iter())
        .filter(|space| {
            !crate::spaces::exists(db.state(), space)
                && !crate::removed_spaces::is_removed(db.state(), space)
                && !files_kept(space)
        })
        .collect())
}

/// Remove a batch of the events of the gone space `id`, unless it came
/// back since its removal was read; whether it removed any.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    let state = tx.state();
    let back = crate::spaces::exists(&state, id) || crate::removed_spaces::is_removed(&state, id);
    if back {
        return Ok(false);
    }
    super::bound::forget_reached(tx, id);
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
