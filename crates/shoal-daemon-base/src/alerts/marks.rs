//! The marks an alert to a space takes after it is recorded: that its
//! agent read it, that it wakes the agent, and that it carries a turn's
//! final message.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;
use shoal_store::Write;

/// Mark `alert` of the space `recipient` read.
pub fn mark_read(tx: &Write<'_>, recipient: &SpaceId, alert: MarkedAlert) -> Result<()> {
    tx.execute(
        "UPDATE alerts SET read=1 WHERE id=?1 AND seq=?2 AND recipient_id=?3",
        params![alert.id, alert.seq, recipient],
    )?;
    Ok(())
}

/// Have the unread alert `id` wake its agent.
pub fn mark_waking(tx: &Write<'_>, id: i64) -> Result<()> {
    tx.execute("UPDATE alerts SET wakes=1 WHERE id=?1", [id])?;
    Ok(())
}

/// Record that the alerts `ids` carry a turn's final message.
pub fn mark_in_chat(tx: &Write<'_>, ids: &[i64]) -> Result<()> {
    for id in ids {
        tx.execute("UPDATE alerts SET in_chat=1 WHERE id=?1", [id])?;
    }
    Ok(())
}

/// Mark read the user's unread alerts that carry a turn's final message of
/// the space `sender`.
pub fn mark_read_in_chat(tx: &Write<'_>, sender: &SpaceId) -> Result<()> {
    tx.execute(
        "UPDATE alerts SET read=1 WHERE recipient_id=?2 AND read=0 AND in_chat
            AND sender='space' AND space_id=?1",
        [sender, &SpaceId::root()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
