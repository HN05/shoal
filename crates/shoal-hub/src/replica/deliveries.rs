use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::Delivery,
        changes::{Change, Member},
        cursors::Cursor,
    },
};
use shoal_replica::kinds::is_state;

/// A machine's state records as of `cursor`.
pub(crate) fn snapshot(cursor: Cursor, members: Vec<Member>) -> Delivery {
    let members = (members.into_iter())
        .filter(|member| is_state(member.record.key().kind))
        .collect();
    Delivery::Snapshot { cursor, members }
}

/// The changes to state records of the batches numbered after `after`
/// and through `cursor`, or none when they change no state record.
pub(crate) fn batch(after: Sequence, cursor: Cursor, changes: &[Change]) -> Option<Delivery> {
    let changes = state_changes(changes);
    (!changes.is_empty()).then_some(Delivery::Batch {
        after,
        cursor,
        changes,
    })
}

pub(crate) fn state_changes(changes: &[Change]) -> Vec<Change> {
    (changes.iter())
        .filter(|change| is_state(change.key().kind))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
