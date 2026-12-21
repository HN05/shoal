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

pub(super) fn changed_workspaces(changes: &Changes) -> Option<BTreeSet<SpaceId>> {
    let Changes::Keys(keys) = changes else {
        return None;
    };
    let spaces = (keys.iter())
        .filter(|(kind, _)| *kind == SpaceKind::NAME)
        .map(|(_, key)| SpaceId::from(key.as_str().to_owned()));
    Some(spaces.collect())
}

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
