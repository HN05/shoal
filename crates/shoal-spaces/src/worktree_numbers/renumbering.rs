use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_protocol::hub::worktrees::NumberedWorktree;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Holding {
    pub worktree: WorktreeId,
    pub number: WorktreeNumber,
}

/// The number of a new worktree: the first spare no worktree holds. Past the
/// last spare it is above every number held, where another machine's are less
/// likely, and without a hub the smallest free.
pub(super) fn next(
    in_use: impl IntoIterator<Item = WorktreeNumber>,
    spares: &[WorktreeNumber],
) -> WorktreeNumber {
    let in_use: BTreeSet<WorktreeNumber> = in_use.into_iter().collect();
    if let Some(spare) = spares.iter().find(|spare| !in_use.contains(spare)) {
        return *spare;
    }
    match in_use.last() {
        Some(last) if !spares.is_empty() => {
            let last = last.max(spares.iter().max().unwrap_or(last));
            WorktreeNumber::new(last.get().saturating_add(1))
        }
        _ => WorktreeNumber::smallest_free(in_use),
    }
}

/// The worktrees of `held` whose number changes, each with its old and new
/// one: those `given` names take the hub's, and one the hub has yet to number
/// moves out of the way of those.
pub(super) fn renumbering(
    held: &[Holding],
    given: &[NumberedWorktree],
    spares: &[WorktreeNumber],
) -> Vec<(WorktreeId, WorktreeNumber, WorktreeNumber)> {
    let given: BTreeMap<&WorktreeId, WorktreeNumber> = (given.iter())
        .map(|numbered| (&numbered.worktree, numbered.number))
        .collect();
    let taken: BTreeSet<WorktreeNumber> = (held.iter())
        .filter_map(|holding| given.get(&holding.worktree).copied())
        .collect();
    let mut in_use = taken.clone();
    in_use.extend(
        (held.iter())
            .filter(|holding| !given.contains_key(&holding.worktree))
            .map(|holding| holding.number),
    );
    let mut changed = Vec::new();
    for Holding { worktree, number } in held {
        let new = match given.get(worktree) {
            Some(given) => *given,
            None if taken.contains(number) => {
                let next = next(in_use.iter().copied(), spares);
                in_use.insert(next);
                next
            }
            None => continue,
        };
        if new != *number {
            changed.push((worktree.clone(), *number, new));
        }
    }
    changed
}

#[cfg(test)]
mod tests;
