//! Recording a new workspace's worktree: its row, under the next free
//! number, and its space's write access to it, which the space holds.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use super::columns;
use super::pending::{PendingWorktree, rows};
use crate::model::{Access, Workspace};
use crate::state::WorkspaceState;
use crate::store;

/// Record the worktree of `record`, giving it the next free number, with
/// `base` the workspace whose branch its own builds on and `pending` the
/// plan of its creation, and give its space write access to it, which the
/// space holds.
pub(super) fn record_worktree(
    tx: &Write<'_>,
    record: &mut Workspace,
    base: Option<&SpaceId>,
    pending: Option<&PendingWorktree>,
) -> Result<()> {
    record.identify_worktree(store::spaces::free_worktree_number(&tx.state()));
    let (branch, start_commit, made_for) = columns::head_columns(&record.head);
    let (base_commit, base_ref, git_dir) = columns::checkout_columns(&record.checkout);
    // The worktree starts on its branch, which it has observed.
    let observed = shoal_store::workspace_records::StoredWorkspace {
        observed_branch: branch.cloned(),
        ..Default::default()
    };
    let observed = Json::<shoal_store::workspace_records::WorkspaceRecord>::new(observed);
    tx.execute(
        "INSERT INTO workspaces (id,path,branch,state,git_dir,base_commit,base_ref,setup_finished,record,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,worktree_number) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![
            record.repository.worktree.id,
            record.path.to_str(),
            branch,
            record.state,
            git_dir,
            base_commit,
            base_ref,
            record.state == WorkspaceState::Ready,
            observed,
            base,
            start_commit,
            made_for,
            record.setup_skipped,
            rows::plan_column(pending),
            record.repository.worktree.number,
        ],
    )?;
    crate::spaces::records::put_records(tx, &record.id)?;
    if let Some(plan) = pending {
        rows::put(tx, &record.id, plan);
    }
    let worktree = &record.repository.worktree.id;
    crate::accesses::records::grant(tx, &record.id, worktree, Access::Write, true);
    Ok(())
}
