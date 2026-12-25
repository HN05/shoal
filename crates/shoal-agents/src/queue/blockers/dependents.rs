use std::collections::BTreeSet;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::agent_queue::AgentQueueKind;
use shoal_store::space_records::{BY_WORKTREE, SpaceKind};
use shoal_store::watches::{Interest, Route, SpaceDependents};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State};

use super::records::{self, BlockerRecordKind};
use crate::state::BlockerKind;

/// A space's completion reaches them through [`WaitingOnCompletion`].
pub fn interests() -> [Interest; 4] {
    [
        Interest::all::<Entry>(),
        Interest::all::<Blocker>(),
        Interest::space_dependents::<SpaceKind, WaitingOnSpace>(),
        Interest::all::<Worktree>(),
    ]
}

struct Entry;

impl Route for Entry {
    type Source = AgentQueueKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        keys([before, after].into_iter().flat_map(|state| {
            let own = state.get::<AgentQueueKind>(key);
            let own = own.and_then(|entry| entry.space_id.clone());
            own.into_iter()
                .chain(waiting(state, BlockerKind::Launch, key.as_str()))
        }))
    }
}

struct Blocker;

impl Route for Blocker {
    type Source = BlockerRecordKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        keys([before, after].into_iter().filter_map(|state| {
            let blocker = state.get::<BlockerRecordKind>(key)?;
            entry_space(state, &blocker.entry_id)
        }))
    }
}

pub struct WaitingOnSpace;

impl SpaceDependents for WaitingOnSpace {
    type Target = SpaceKind;

    fn dependents(state: &State, space: &SpaceId) -> Vec<Key> {
        keys(waiting(state, BlockerKind::Space, space.as_str()).into_iter())
    }
}

struct Worktree;

impl Route for Worktree {
    type Source = WorkspaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        keys([before, after].into_iter().flat_map(|state| {
            (state.find::<SpaceKind>(&BY_WORKTREE, key))
                .flat_map(|space| waiting(state, BlockerKind::Space, space.id.as_str()))
        }))
    }
}

/// A completed workspace that links an issue settles the launches that wait for
/// the issue.
pub struct WaitingOnCompletion;

impl SpaceDependents for WaitingOnCompletion {
    type Target = SpaceKind;

    fn dependents(state: &State, space: &SpaceId) -> Vec<Key> {
        let issues = (records::all(state))
            .filter(|blocker| blocker.kind == BlockerKind::Issue)
            .filter_map(|blocker| entry_space(state, &blocker.entry_id));
        keys((waiting(state, BlockerKind::Space, space.as_str()).into_iter()).chain(issues))
    }
}

fn waiting(state: &State, kind: BlockerKind, target: &str) -> Vec<SpaceId> {
    (records::waiting_for(state, kind, target).into_iter())
        .filter_map(|blocker| entry_space(state, &blocker.entry_id))
        .collect()
}

fn entry_space(state: &State, entry: &QueueEntryId) -> Option<SpaceId> {
    shoal_store::agent_queue::get(state, entry)?
        .space_id
        .clone()
}

fn keys(spaces: impl Iterator<Item = SpaceId>) -> Vec<Key> {
    let spaces: BTreeSet<_> = spaces.collect();
    (spaces.iter()).map(|id| Key::new(id.as_str())).collect()
}

#[cfg(test)]
mod tests;
