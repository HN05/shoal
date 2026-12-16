//! Recording a new workspace's worktree: its row, under the next free
//! number, and its space's write access to it, which the space holds.
use anyhow::{Result, ensure};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Write;
use shoal_store::workspace_records::{
    StoredCheckout, StoredHead, StoredWorkspace, WorkspaceRow, WorkspaceWriter,
};

use super::pending::{PendingWorktree, rows};
use crate::model::{Access, Workspace};
use crate::state::WorkspaceState;
use crate::store;

/// Refuses a worktree this machine has already, as a restore or import of
/// one that was restored here meanwhile would bring it back twice.
fn ensure_worktree_absent(state: &shoal_store::State, id: &WorktreeId) -> Result<()> {
    ensure!(
        store::spaces::worktree_row(state, id).is_none(),
        "worktree {id} is on this machine already; remove the space that works in it first"
    );
    Ok(())
}

/// Record the worktree of `record`, giving it the next free number, with
/// `base` the worktree whose branch its own builds on and `pending` the
/// plan of its creation, and give its space write access to it, which the
/// space holds.
pub(super) fn record_worktree(
    tx: &Write<'_>,
    record: &mut Workspace,
    base: Option<&WorktreeId>,
    pending: Option<&PendingWorktree>,
) -> Result<()> {
    let id = record.repository.worktree.id.clone();
    ensure_worktree_absent(&tx.state(), &id)?;
    let number = store::spaces::free_worktree_number(&tx.state());
    let labels = crate::restore::records::kept_labels(&tx.state(), &record.id, &id);
    record.identify_worktree(id, number);
    // The worktree starts on its branch, which it has observed.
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
    crate::accesses::records::grant(tx, &record.id, worktree, Access::Write, true);
    Ok(())
}

#[cfg(test)]
mod tests;
