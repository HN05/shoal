//! The records of spaces that the agent queue's admission weighs: whether
//! a space is done or blocked, and whether a move or conversion takes it.
use shoal_ids::space_ids::SpaceId;
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, State};

use crate::progress::rows::ProgressKind;
use crate::space_operations::SpaceOperations;
use crate::spaces::done::rows::CompletionKind;
use crate::spaces::export::records::taken::TakenKind;

pub fn interests() -> [Interest; 4] {
    [
        Interest::all::<CompletionKind>(),
        Interest::all::<Blockers>(),
        Interest::all::<TakenKind>(),
        Interest::all::<SpaceOperations>(),
    ]
}

/// A space's progress reaches admission only when what blocks the space
/// changes, not with its status line or its steps alone.
struct Blockers;

impl Route for Blockers {
    type Source = ProgressKind;
    type Target = ProgressKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let id = SpaceId::from(key.as_str().to_owned());
        (blockers(before, &id) != blockers(after, &id))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

/// Whether the space `id` is blocked, and every target that blocks it or
/// one of its steps; a space without progress has none.
fn blockers(state: &State, id: &SpaceId) -> (bool, Vec<String>) {
    let Some(progress) = crate::progress::current(state, id) else {
        return (false, Vec::new());
    };
    let targets = progress.all_blockers();
    let targets = targets.map(|(_, blocker)| blocker.target.clone()).collect();
    (progress.blocked(), targets)
}

#[cfg(test)]
mod tests;
