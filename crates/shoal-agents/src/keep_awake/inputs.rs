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

/// Ownership of an agent changes which spaces above receive the activity of the
/// spaces below.
pub fn watch(agents: &Agents) -> Watch {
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

pub(super) fn affected(state: &State, changes: Changes) -> Option<HashSet<SpaceId>> {
    let Changes::Keys(keys) = changes else {
        return None;
    };
    let changed = (keys.into_iter())
        .filter(|(kind, _)| *kind == SpaceKind::NAME)
        .map(|(_, key)| SpaceId::from(key.as_str().to_owned()));
    Some(changed.flat_map(|id| lineage(state, id)).collect())
}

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

fn lineage(state: &State, id: SpaceId) -> impl Iterator<Item = SpaceId> {
    let above = tree::above(state, &id);
    std::iter::once(id).chain(above)
}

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

struct QueuedSpace;

impl Route for QueuedSpace {
    type Source = QueuedEntryKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let entry = |_: &State| Some(QueueEntryId::from(key.as_str().to_owned()));
        entry_spaces(before, after, entry)
    }
}

struct BlockedSpace;

impl Route for BlockedSpace {
    type Source = BlockerRecordKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let entry = |state: &State| Some(state.get::<BlockerRecordKind>(key)?.entry_id.clone());
        entry_spaces(before, after, entry)
    }
}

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
