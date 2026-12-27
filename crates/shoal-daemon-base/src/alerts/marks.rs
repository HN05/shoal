//! The marks an alert takes from a recipient after it is recorded: that its
//! agent read it, that it wakes the agent, and that it carries a turn's
//! final message.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{MarkedAlert, Sender};
use shoal_store::Write;

use super::receipts::{self, Receipt};

/// Mark `alert` read by the space `recipient`, or by the user without one,
/// while its number is still the alert's at that place.
pub fn mark_read(tx: &Write<'_>, recipient: Option<&SpaceId>, alert: MarkedAlert) {
    let at_place = receipts::received(&tx.state(), alert.id, recipient)
        .is_some_and(|received| received.seq == alert.seq);
    if at_place {
        receipts::change(tx, alert.id, recipient, |receipt| receipt.read = true);
    }
}

/// Have the unread alert `id` wake the agent of the space `recipient`.
pub fn mark_waking(tx: &Write<'_>, id: i64, recipient: &SpaceId) {
    receipts::change(tx, id, Some(recipient), |receipt| receipt.wakes = true);
}

/// Record that the alerts `ids` carry a turn's final message.
pub fn mark_in_chat(tx: &Write<'_>, ids: &[i64]) {
    let state = tx.state();
    for &id in ids {
        for received in receipts::receipts(&state, id) {
            receipts::change(tx, id, received.recipient(), Receipt::mark_in_chat);
        }
    }
}

/// Mark read the user's unread alerts that carry a turn's final message of
/// the space `sender`.
pub fn mark_read_in_chat(tx: &Write<'_>, sender: &SpaceId) {
    let state = tx.state();
    let carried = (receipts::unread_of(&state, None).into_iter()).filter(|received| {
        received.in_chat()
            && received.sender == Sender::Space
            && received.space_id.as_ref() == Some(sender)
    });
    for received in carried {
        receipts::change(tx, received.id, None, |receipt| receipt.read = true);
    }
}

#[cfg(test)]
mod tests;
