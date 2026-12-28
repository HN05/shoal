use anyhow::{Result, ensure};
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_store::Write;
use shoal_store::workspace_records::{
    StoredCheckout, StoredHead, StoredWorkspace, WorkspaceRow, WorkspaceWriter,
};

use super::pending::{PendingWorktree, rows};
use crate::model::{Access, Workspace};
use crate::state::WorkspaceState;
use crate::store;

/// A restore or import of a worktree restored here meanwhile would bring it
/// back twice.
fn ensure_worktree_absent(state: &shoal_store::State, id: &WorktreeId) -> Result<()> {
    ensure!(
        store::spaces::worktree_row(state, id).is_none(),
        "worktree {id} is on this machine already; remove the space that works in it first"
    );
    Ok(())
}

/// A restored worktree's record gives the other spaces their accesses back and
/// goes.
pub(super) fn record_worktree(
    tx: &Write<'_>,
    record: &mut Workspace,
    access: Access,
    (base, pending): (Option<&WorktreeId>, Option<&PendingWorktree>),
) -> Result<()> {
    let id = record.repository.worktree.id.clone();
    ensure_worktree_absent(&tx.state(), &id)?;
    let number = worktree_number(&tx.state(), &id);
    let labels = crate::restore::records::kept_labels(&tx.state(), &record.id, &id);
    record.identify_worktree(id, number);
    let observed = StoredWorkspace {
        labels,
        observed_branch: record.branch().cloned(),
        ..Default::default()
    };
    let row = WorkspaceRow {
        id: record.repository.worktree.id.clone(),
        repository_id: record.repository_id().clone(),
        path: record.path.clone(),
        worktree_number: record.repository.worktree.number,
        state: record.state,
        returns_to: None,
        head: StoredHead::from(record.head.clone()),
        checkout: StoredCheckout::from(record.checkout.clone()),
        base_worktree_id: base.cloned(),
        setup_finished: record.state == WorkspaceState::Ready,
        setup_skipped: record.setup_skipped,
        builds_on: record.builds_on,
        record: observed,
    };
    tx.put(&WorkspaceWriter::new(), row);
    if let Some(plan) = pending {
        rows::put(tx, &record.repository.worktree.id, plan);
    }
    let worktree = &record.repository.worktree.id;
    let hold = Some(crate::model::WorktreeHold::default());
    crate::accesses::records::grant(tx, &record.id, worktree, access, hold);
    crate::worktree_removals::records::give_back(tx, worktree);
    Ok(())
}

fn worktree_number(state: &shoal_store::State, id: &WorktreeId) -> WorktreeNumber {
    use crate::worktree_removals::records;
    match records::read(state, id) {
        Some(removed) => removed.number,
        None => store::spaces::free_worktree_number(state, records::numbers(state)),
    }
}

#[cfg(test)]
mod tests;
