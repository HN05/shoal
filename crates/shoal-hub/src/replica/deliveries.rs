use shoal_protocol::subscriptions::{
    catch_up::Delivery,
    changes::{Change, Member},
    cursors::Cursor,
};
use shoal_replica::kinds::is_state;

/// A machine's state records as of `cursor`.
pub(crate) fn snapshot(cursor: Cursor, members: Vec<Member>) -> Delivery {
    let members = (members.into_iter())
        .filter(|member| is_state(member.record.key().kind))
        .collect();
    Delivery::Snapshot { cursor, members }
}

pub(crate) fn state_changes(changes: &[Change]) -> Vec<Change> {
    (changes.iter())
        .filter(|change| changes_state(change))
        .cloned()
        .collect()
}

pub(crate) fn changes_state(change: &Change) -> bool {
    is_state(change.key().kind)
}

#[cfg(test)]
mod tests;
