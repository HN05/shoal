use shoal_store::Write;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;

fn worked(tx: &Write<'_>) -> (SpaceId, WorktreeId) {
    let workspace = seeds::ready_workspace(tx, "repo", "work", "topic").unwrap();
    (workspace.id, workspace.repository.worktree.id)
}

#[test]
fn a_ready_worktree_takes_a_space_once_none_works_there() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (worker, worktree) = worked(&tx);

    let refused = ensure_takes_worker(&tx.state(), &worktree).unwrap_err();

    assert!(refused.to_string().contains("--read"), "{refused}");
    crate::spaces::records::work_in(&tx, &worker, None);
    ensure_takes_worker(&tx.state(), &worktree).unwrap();
}

#[test]
fn a_worktree_that_is_not_ready_takes_no_space() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (worker, worktree) = worked(&tx);
    crate::spaces::records::work_in(&tx, &worker, None);
    crate::spaces::records::update_worktree(&tx, &worktree, |row| {
        row.state = WorkspaceState::Failed;
    });

    let refused = ensure_takes_worker(&tx.state(), &worktree).unwrap_err();

    assert!(refused.to_string().contains("failed"), "{refused}");
}
