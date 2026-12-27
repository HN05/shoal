use std::collections::{BTreeMap, BTreeSet};

use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_protocol::hub::worktrees::ReportedWorktree;

pub(super) const SPARES: usize = 3;

/// The numbers the hub holds as a report arrives.
#[derive(Debug, Default)]
pub(super) struct Held {
    /// Those of the worktrees other machines have.
    pub elsewhere: BTreeMap<WorktreeId, WorktreeNumber>,
    /// Those it gave the reporting machine's worktrees before. A machine that
    /// lost its answer reports its own numbers again and keeps these.
    pub given: BTreeMap<WorktreeId, WorktreeNumber>,
    pub spares: BTreeMap<WorktreeNumber, MemberId>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Numbered {
    /// One for each worktree of the report, in its order.
    pub numbers: Vec<WorktreeNumber>,
    /// The spares of the reporting machine, smallest first.
    pub spares: Vec<WorktreeNumber>,
}

/// A worktree the hub numbers keeps that number, also where a move brings it
/// to another machine before its old one drops it. Any other keeps its
/// machine's number unless another worktree or another machine's spare holds
/// it, and else takes the smallest that is free.
pub(super) fn number(held: &Held, member: &MemberId, reported: &[ReportedWorktree]) -> Numbered {
    let known = |worktree: &WorktreeId| {
        (held.elsewhere.get(worktree))
            .or(held.given.get(worktree))
            .copied()
    };
    let mut in_use: BTreeSet<WorktreeNumber> = held.elsewhere.values().copied().collect();
    in_use.extend(
        reported
            .iter()
            .filter_map(|reported| known(&reported.worktree)),
    );
    let mut numbers = Vec::new();
    for ReportedWorktree {
        worktree, number, ..
    } in reported
    {
        let taken = |number: &WorktreeNumber| {
            in_use.contains(number) || (held.spares.get(number)).is_some_and(|of| of != member)
        };
        let number = match known(worktree) {
            Some(known) => known,
            None if number.get() > 0 && !taken(number) => *number,
            None => smallest_free(&in_use, held.spares.keys()),
        };
        in_use.insert(number);
        numbers.push(number);
    }
    let mut spares: BTreeSet<WorktreeNumber> = (held.spares.iter())
        .filter(|(number, of)| *of == member && !in_use.contains(number))
        .map(|(number, _)| *number)
        .collect();
    while spares.len() < SPARES {
        let others = held.spares.keys().chain(&spares);
        spares.insert(smallest_free(&in_use, others));
    }
    Numbered {
        numbers,
        spares: spares.into_iter().collect(),
    }
}

fn smallest_free<'a>(
    in_use: &'a BTreeSet<WorktreeNumber>,
    spares: impl Iterator<Item = &'a WorktreeNumber>,
) -> WorktreeNumber {
    WorktreeNumber::smallest_free(in_use.iter().chain(spares).copied())
}

#[cfg(test)]
mod tests;
