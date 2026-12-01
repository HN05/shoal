//! Deleting the events retention no longer keeps. Each deletion first
//! raises `journal_pruned` to the highest ID it deletes, which followers
//! read as a gap.
use crate::Write;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

/// Forget the events of the gone spaces `ids`, except those of a space
/// that came back since its removal was read.
pub fn forget_spaces(tx: &Write<'_>, ids: &[SpaceId]) -> Result<()> {
    for id in ids {
        tx.execute(
            "UPDATE journal_pruned SET id=MAX(id, (SELECT COALESCE(MAX(id),0)
                FROM space_events WHERE space_id=?1))",
            [id],
        )?;
        tx.execute(
            "DELETE FROM space_events WHERE space_id=?1
                AND ?1 NOT IN (SELECT id FROM spaces)
                AND ?1 NOT IN (SELECT space_id FROM removed_spaces)",
            [id],
        )?;
    }
    Ok(())
}

/// Forget Shoal's own events recorded before `time`.
pub fn forget_shoal_before(tx: &Write<'_>, time: UnixTime) -> Result<()> {
    tx.execute(
        "UPDATE journal_pruned SET id=MAX(id, (SELECT COALESCE(MAX(id),0)
            FROM space_events WHERE space_id IS NULL AND created_at<?1))",
        [time],
    )?;
    tx.execute(
        "DELETE FROM space_events WHERE space_id IS NULL AND created_at<?1",
        [time],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
