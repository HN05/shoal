//! Taking back alerts before they are read.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;
use shoal_store::Write;

/// Delete `alert` while it is unread; whether it was.
pub fn retract_unread(tx: &Write<'_>, alert: MarkedAlert) -> Result<bool> {
    let deleted = tx.execute(
        "DELETE FROM alerts WHERE id=?1 AND seq=?2 AND read=0",
        params![alert.id, alert.seq],
    )?;
    Ok(deleted > 0)
}

/// Delete the unread alerts about `subject` that the space `recipient`
/// holds, or the user without one; whether there were any.
pub fn retract_unread_about(
    tx: &Write<'_>,
    subject: &str,
    recipient: Option<&SpaceId>,
) -> Result<bool> {
    let deleted = tx.execute(
        "DELETE FROM alerts WHERE subject=?1 AND read=0 AND recipient_id=?2",
        params![subject, SpaceId::or_root(recipient)],
    )?;
    Ok(deleted > 0)
}

#[cfg(test)]
mod tests;
