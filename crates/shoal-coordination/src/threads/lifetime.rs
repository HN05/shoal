use std::collections::HashSet;

use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use super::{holds, party_numbers, stored};

/// A thread no live space numbers ends, since nothing can select it any
/// more.
pub(super) fn ends(state: &State, id: i64, forgotten: &SpaceId) -> bool {
    let Some(thread) = stored::get(state, id) else {
        return false;
    };
    let numbering = std::iter::once(thread.space_id.clone())
        .chain(
            party_numbers::of_thread(state, id)
                .into_iter()
                .map(|(space, _)| space),
        )
        .filter(|space| space != forgotten);
    let mut live = 0;
    for space in numbering {
        if shoal_store::removed_spaces::is_removed(state, &space) {
            return false;
        }
        live += usize::from(shoal_store::spaces::exists(state, &space));
    }
    if live == 0 {
        return true;
    }
    let holders =
        live + elsewhere(state, thread, forgotten) + usize::from(user_takes_part(state, thread));
    holders <= 1 && holds::of_thread(state, id).is_empty()
}

fn elsewhere(state: &State, thread: &stored::StoredThread, forgotten: &SpaceId) -> usize {
    let parties: HashSet<&SpaceId> = [Some(&thread.holder_id), thread.opener_id.as_ref()]
        .into_iter()
        .flatten()
        .filter(|party| !party.is_root() && *party != forgotten)
        .filter(|party| {
            !shoal_store::spaces::exists(state, party)
                && !shoal_store::removed_spaces::is_removed(state, party)
        })
        .collect();
    parties.len()
}

fn user_takes_part(state: &State, thread: &stored::StoredThread) -> bool {
    let is_user = |party: &SpaceId| party.is_root();
    thread.opener_id.as_ref().is_some_and(is_user)
        || is_user(&thread.holder_id)
        || stored::holders(state, thread.id).iter().any(is_user)
        || (stored::posts(state, thread.id).iter())
            .any(|post| post.sender_id.as_ref().is_some_and(is_user))
}

#[cfg(test)]
mod tests;
