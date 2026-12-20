//! The record changes that can change what a space contributes to keeping
//! the machine awake, and the spaces each change affects.
use std::collections::HashSet;

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::agent_queue::AgentQueueKind;
use shoal_store::agent_states::AgentStateKind;
use shoal_store::executions::RecordedExecutionKind;
use shoal_store::kinds::Kind;
use shoal_store::parent_records::ParentKind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::{Changes, Interest, Route, Watch};
use shoal_store::{Key, State, tree};

use crate::{
    Agents, handed_runs::RunKind, queue::blockers::records::BlockerRecordKind,
    queue::store::record::QueuedEntryKind, saved_agents::rows::SavedWorkKind,
    turn_state::store::StateKind,
};

/// Register for every change that can change a space's contribution, each
/// as its space. Ownership of an agent changes which spaces above receive
/// the activity of the spaces below.
pub(super) fn watch(agents: &Agents) -> Watch {
    let mut interests = vec![
        Interest::in_any_space::<StateKind>(),
        Interest::in_any_space::<AgentStateKind>(),
        Interest::in_any_space::<RecordedExecutionKind>(),
        Interest::in_any_space::<AgentQueueKind>(),
        Interest::all::<QueuedSpace>(),
        Interest::all::<BlockedSpace>(),
        Interest::in_any_space::<SavedWorkKind>(),
        Interest::in_any_space::<RunKind>(),
        Interest::all::<Lineage>(),
    ];
    interests.extend(agents.records.links().open_pr_interests());
    interests.extend(agents.records.spaces().done_interests());
    interests.extend(agents.records.spaces().conversion_interests());
    agents.store.watch_records(interests)
}

/// The spaces whose contribution `changes` may have changed, as of
/// `state`; none when every space needs reading again.
pub(super) fn affected(state: &State, changes: Changes) -> Option<HashSet<SpaceId>> {
    let Changes::Keys(keys) = changes else {
        return None;
    };
    let changed = (keys.into_iter())
        .filter(|(kind, _)| *kind == SpaceKind::NAME)
        .map(|(_, key)| SpaceId::from(key.as_str().to_owned()));
    Some(changed.flat_map(|id| lineage(state, id)).collect())
}

/// Combine `changes` into those still `pending`.
pub(super) fn combined(pending: Option<Changes>, changes: Changes) -> Changes {
    match (pending, changes) {
        (Some(Changes::Keys(mut pending)), Changes::Keys(keys)) => {
            pending.extend(keys);
            Changes::Keys(pending)
        }
        (None, changes) => changes,
        _ => Changes::Rebuild,
    }
}

/// The space `id` and the spaces above it, which may receive its activity.
fn lineage(state: &State, id: SpaceId) -> impl Iterator<Item = SpaceId> {
    let above = tree::above(state, &id);
    std::iter::once(id).chain(above)
}

/// A space's move or removal changes what its old and its new spaces
/// above receive.
struct Lineage;

impl Route for Lineage {
    type Source = ParentKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let id = SpaceId::from(key.as_str().to_owned());
        [before, after]
            .into_iter()
            .flat_map(|state| lineage(state, id.clone()))
            .map(|space| Key::new(space.as_str()))
            .collect()
    }
}

/// A queue entry's start, such as a launch that failed, as the space its
/// entry starts in.
struct QueuedSpace;

impl Route for QueuedSpace {
    type Source = QueuedEntryKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let entry = |_: &State| Some(QueueEntryId::from(key.as_str().to_owned()));
        entry_spaces(before, after, entry)
    }
}

/// What blocks a queue entry, such as a launch another machine could not
/// queue as it is, as the space its entry starts in.
struct BlockedSpace;

impl Route for BlockedSpace {
    type Source = BlockerRecordKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let entry = |state: &State| Some(state.get::<BlockerRecordKind>(key)?.entry_id.clone());
        entry_spaces(before, after, entry)
    }
}

/// The spaces of the queue entry `entry` reads from each of `before` and
/// `after`.
fn entry_spaces(
    before: &State,
    after: &State,
    entry: impl Fn(&State) -> Option<QueueEntryId>,
) -> Vec<Key> {
    [before, after]
        .into_iter()
        .filter_map(|state| {
            let entry = Key::new(entry(state)?.as_str());
            state.get::<AgentQueueKind>(&entry)?.space_id.as_ref()
        })
        .map(|space| Key::new(space.as_str()))
        .collect()
}

#[cfg(test)]
mod tests;
