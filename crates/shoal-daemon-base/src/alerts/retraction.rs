//! Taking back alerts before they are read.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::MarkedAlert;
use shoal_store::{State, Write};

use super::record;

/// Whether this machine keeps `alert` unread: not read, not pruned once read
/// and not taken back.
pub fn kept_unread(state: &State, alert: MarkedAlert) -> bool {
    record::get(state, alert.id).is_some_and(|kept| kept.seq == alert.seq && !kept.read)
}

/// Delete `alert` while it is unread; whether it was.
pub fn retract_unread(tx: &Write<'_>, alert: MarkedAlert) -> bool {
    kept_unread(&tx.state(), alert) && record::delete(tx, [alert.id])
}

/// Delete the unread alerts about `subject` that the space `recipient`
/// holds, or the user without one; whether there were any.
pub fn retract_unread_about(tx: &Write<'_>, subject: &str, recipient: Option<&SpaceId>) -> bool {
    let about = record::unread_of(&tx.state(), recipient).into_iter();
    let about = about.filter(|kept| kept.subject() == Some(subject));
    record::delete(tx, about.map(|kept| kept.id))
}

#[cfg(test)]
mod tests;
