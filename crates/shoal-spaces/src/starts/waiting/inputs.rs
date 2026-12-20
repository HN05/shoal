//! Routes from what a waiting preparation reads in this subsystem to the
//! workspace it prepares: its own record, its space's blockers, and the
//! base space or copied workspace its creation waits on.
use std::collections::BTreeSet;
use std::marker::PhantomData;

use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::Kind;
use shoal_store::space_records::{BY_WORKTREE, SpaceKind};
use shoal_store::watches::{Changes, Interest, Route};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State};

use super::records::{self, WaitingKind};
use crate::progress::rows::ProgressKind;
use crate::workspace::creation::pending::{awaited_spaces, rows::PendingPlanKind};

pub fn interests() -> [Interest; 5] {
    [
        Interest::all::<Own<WaitingKind>>(),
        Interest::all::<Own<ProgressKind>>(),
        Interest::all::<Awaited<SpaceKind>>(),
        Interest::all::<AwaitedWorktree<WorkspaceKind>>(),
        Interest::all::<AwaitedWorktree<PendingPlanKind>>(),
    ]
}

/// The workspaces whose waiting preparation `changes` names, each by the
/// [`SpaceKind`] key its routes give; `None` for every one.
pub(super) fn changed_workspaces(changes: &Changes) -> Option<BTreeSet<SpaceId>> {
    let Changes::Keys(keys) = changes else {
        return None;
    };
    let spaces = (keys.iter())
        .filter(|(kind, _)| *kind == SpaceKind::NAME)
        .map(|(_, key)| SpaceId::from(key.as_str().to_owned()));
    Some(spaces.collect())
}

/// A change to a record of `K` reaches the space it belongs to, while that
/// space's preparation waits.
struct Own<K>(PhantomData<K>);

impl<K: Kind> Route for Own<K> {
    type Source = K;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let spaces = [before, after]
            .into_iter()
            .filter_map(|state| state.get::<K>(key).and_then(K::space));
        keys(spaces.filter(|space| waits(before, space) || waits(after, space)))
    }
}

/// A change to a space, a record of `K` keyed by the space, reaches the
/// waiting preparations whose creation waits on it.
struct Awaited<K>(PhantomData<K>);

impl<K: Kind> Route for Awaited<K> {
    type Source = K;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let space = SpaceId::from(key.as_str().to_owned());
        keys(
            [before, after]
                .into_iter()
                .flat_map(|state| awaiting(state, &space)),
        )
    }
}

/// A change to a record of `K` keyed by a worktree reaches the waiting
/// preparations whose creation waits on a space working in it.
struct AwaitedWorktree<K>(PhantomData<K>);

impl<K: Kind> Route for AwaitedWorktree<K> {
    type Source = K;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        keys([before, after].into_iter().flat_map(|state| {
            (state.find::<SpaceKind>(&BY_WORKTREE, key))
                .flat_map(|space| awaiting(state, &space.id))
                .collect::<Vec<_>>()
        }))
    }
}

fn waits(state: &State, space: &SpaceId) -> bool {
    records::of(state, space).is_some()
}

/// The workspaces whose waiting preparation's creation waits on `space`.
fn awaiting(state: &State, space: &SpaceId) -> Vec<SpaceId> {
    (state.all::<WaitingKind>())
        .map(|waiting| &waiting.workspace_id)
        .filter(|workspace| awaited_spaces(state, workspace).contains(space))
        .cloned()
        .collect()
}

fn keys(spaces: impl Iterator<Item = SpaceId>) -> Vec<Key> {
    let spaces: BTreeSet<_> = spaces.collect();
    (spaces.iter()).map(|id| Key::new(id.as_str())).collect()
}

#[cfg(test)]
mod tests;
