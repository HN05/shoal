//! The marks an alert to a space takes after it is recorded: that its
//! agent read it, that it wakes the agent, and that it carries a turn's
//! final message.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{MarkedAlert, Sender};
use shoal_store::Write;

use super::record;

/// Mark `alert` of the space `recipient` read, or of the user without one,
/// while its number is still the alert's at that place.
pub fn mark_read(tx: &Write<'_>, recipient: Option<&SpaceId>, alert: MarkedAlert) {
    let Some(mut kept) = record::get(&tx.state(), alert.id).cloned() else {
        return;
    };
    if kept.seq == alert.seq && kept.recipient() == recipient {
        kept.read = true;
        record::put(tx, kept);
    }
}

/// Have the unread alert `id` wake its agent.
pub fn mark_waking(tx: &Write<'_>, id: i64) {
    record::change(tx, id, |kept| kept.wakes = true);
}

/// Record that the alerts `ids` carry a turn's final message.
pub fn mark_in_chat(tx: &Write<'_>, ids: &[i64]) {
    for &id in ids {
        record::change(tx, id, record::Kept::mark_in_chat);
    }
}

/// Mark read the user's unread alerts that carry a turn's final message of
/// the space `sender`.
pub fn mark_read_in_chat(tx: &Write<'_>, sender: &SpaceId) {
    let carried = (record::unread_of(&tx.state(), None).into_iter()).filter(|kept| {
        kept.in_chat() && kept.sender == Sender::Space && kept.space_id.as_ref() == Some(sender)
    });
    for mut kept in carried {
        kept.read = true;
        record::put(tx, kept);
    }
}

#[cfg(test)]
mod tests;
