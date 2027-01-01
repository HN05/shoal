use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;
use shoal_store::{State, Write};

use super::{receipts, record};

pub fn kept_unread(state: &State, alert: MarkedAlert) -> bool {
    record::get(state, alert.id).is_some_and(|kept| kept.seq == alert.seq)
        && receipts::unread(state, alert.id)
}

pub fn retract_unread(tx: &Write<'_>, alert: MarkedAlert) -> bool {
    let state = tx.state();
    if !kept_unread(&state, alert) {
        return false;
    }
    for received in receipts::receipts(&state, alert.id) {
        if !received.read {
            receipts::delete_for(tx, received.recipient(), [alert.id]);
        }
    }
    true
}

pub fn retract_unread_of(tx: &Write<'_>, alert: MarkedAlert, recipient: Option<&SpaceId>) -> bool {
    receipts::received(&tx.state(), alert.id, recipient)
        .is_some_and(|received| received.seq == alert.seq && !received.read)
        && receipts::delete_for(tx, recipient, [alert.id])
}

pub fn retract_unread_about(tx: &Write<'_>, subject: &str, recipient: Option<&SpaceId>) -> bool {
    let state = tx.state();
    let about = (receipts::unread_of(&state, recipient).into_iter())
        .filter(|received| received.subject() == Some(subject));
    receipts::delete_for(tx, recipient, about.map(|received| received.id))
}

#[cfg(test)]
mod tests;
