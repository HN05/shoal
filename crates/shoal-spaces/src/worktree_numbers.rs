//! Worktree numbers, which the hub hands out once for every machine. A
//! machine numbers its new worktrees from the spares the hub keeps for it, so
//! none waits for the hub.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_protocol::hub::worktrees::{
    ReportedReplica, ReportedWorktree, WorktreeNumbering, WorktreesReport,
};
use shoal_store::watches::{Interest, Route};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State, Write};

use crate::replicas::records::ReplicaKind;
use crate::worktree_removals::records::{self as removals, RemovedWorktreeKind};

mod renumbering;

use renumbering::Holding;

shoal_store::stored_record! {
    pub(crate) SpareKind(StoredSpare) kind worktree_number_spares {
        fn key(spare: &StoredSpare) -> Key {
            Key::new(spare.number.get().to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = SpareWriter;
    samples = vec![StoredSpare { number: WorktreeNumber::new(4) }];
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSpare {
    number: WorktreeNumber,
}

/// A worktree about to be recorded: one of this ID, with the number it has on
/// the machine it comes from, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: WorktreeId,
    pub number: Option<WorktreeNumber>,
}

impl Identity {
    pub fn unnumbered(id: WorktreeId) -> Self {
        Self { id, number: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renumbered {
    pub from: WorktreeNumber,
    pub to: WorktreeNumber,
    /// Those with access to it.
    pub spaces: Vec<SpaceId>,
}

/// The number the worktree `id` takes here: that of its removal record, else
/// `carried` while no worktree here holds it, else a new one.
pub(crate) fn number_for(
    state: &State,
    id: &WorktreeId,
    carried: Option<WorktreeNumber>,
) -> WorktreeNumber {
    if let Some(removed) = removals::read(state, id) {
        return removed.number;
    }
    let held: Vec<Holding> = holdings(state);
    let holds = |number| held.iter().any(|holding| holding.number == number);
    match carried {
        Some(carried) if !holds(carried) => carried,
        _ => renumbering::next(held.iter().map(|holding| holding.number), &spares(state)),
    }
}

/// What this machine reports to the hub of its worktrees.
pub fn report(state: &State) -> WorktreesReport {
    let mut report = WorktreesReport::default();
    for row in state.all::<WorkspaceKind>() {
        match state.get::<ReplicaKind>(&Key::new(row.id.as_str())) {
            Some(replica) => report.replicas.push(ReportedReplica {
                worktree: row.id.clone(),
                home: replica.home.clone(),
            }),
            None => report.homes.push(ReportedWorktree {
                worktree: row.id.clone(),
                number: row.worktree_number,
                origin: shoal_store::repositories::repository(state, &row.repository_id)
                    .and_then(|repository| repository.origin),
                removed: false,
            }),
        }
    }
    let removed = (state.all::<RemovedWorktreeKind>())
        .filter(|removed| shoal_store::spaces::worktree_row(state, &removed.worktree_id).is_none())
        .map(|removed| ReportedWorktree {
            worktree: removed.worktree_id.clone(),
            number: removed.number,
            origin: None,
            removed: true,
        });
    report.homes.extend(removed);
    // The hub settles clashes among them in this order.
    report.homes.sort_by_key(|reported| reported.number);
    report.replicas.sort_by(|a, b| a.worktree.cmp(&b.worktree));
    report
}

pub fn report_interests() -> Vec<Interest> {
    vec![
        Interest::all::<NumberedWorktrees>(),
        Interest::all::<ReplicaKind>(),
        Interest::all::<RemovedWorktreeKind>(),
    ]
}

/// The worktrees that come, go or change their number.
enum NumberedWorktrees {}

impl Route for NumberedWorktrees {
    type Source = WorkspaceKind;
    type Target = WorkspaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let number =
            |state: &State| (state.get::<WorkspaceKind>(key)).map(|row| row.worktree_number);
        (number(before) != number(after))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

/// Takes the hub's numbers, and returns the worktrees whose number changed.
pub fn take(tx: &Write<'_>, numbering: &WorktreeNumbering) -> Vec<Renumbered> {
    replace_spares(tx, &numbering.spares);
    crate::replicas::homeless::mark(tx, numbering);
    let state = tx.state();
    let changed =
        renumbering::renumbering(&holdings(&state), &numbering.numbers, &numbering.spares);
    (changed.into_iter())
        .map(|(worktree, from, to)| {
            crate::spaces::records::update_worktree(tx, &worktree, |row| row.worktree_number = to);
            removals::renumber(tx, &worktree, to);
            let accesses = crate::accesses::records::accessors(&state, &worktree);
            Renumbered {
                from,
                to,
                spaces: accesses.into_iter().map(|access| access.space).collect(),
            }
        })
        .collect()
}

/// A machine that left its hub numbers its worktrees on its own again.
pub fn forget_spares(tx: &Write<'_>) {
    replace_spares(tx, &[]);
}

fn replace_spares(tx: &Write<'_>, numbers: &[WorktreeNumber]) {
    for number in spares(&tx.state()) {
        let key = Key::new(number.get().to_string());
        tx.remove(&SpareWriter::new(), &key);
    }
    for &number in numbers {
        tx.put(&SpareWriter::new(), StoredSpare { number });
    }
}

/// Smallest first.
fn spares(state: &State) -> Vec<WorktreeNumber> {
    let mut spares: Vec<_> = (state.all::<SpareKind>())
        .map(|spare| spare.number)
        .collect();
    spares.sort();
    spares
}

/// The numbers this machine's worktrees and removal records hold.
fn holdings(state: &State) -> Vec<Holding> {
    let live = (state.all::<WorkspaceKind>()).map(|row| Holding {
        worktree: row.id.clone(),
        number: row.worktree_number,
    });
    let removed = (state.all::<RemovedWorktreeKind>())
        .filter(|removed| shoal_store::spaces::worktree_row(state, &removed.worktree_id).is_none())
        .map(|removed| Holding {
            worktree: removed.worktree_id.clone(),
            number: removed.number,
        });
    live.chain(removed).collect()
}

#[cfg(test)]
mod tests;
