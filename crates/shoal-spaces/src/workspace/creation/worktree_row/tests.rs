use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;

#[test]
fn a_worktree_this_machine_has_is_refused() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let live = store::spaces::worktree_of(&tx.state(), &id).unwrap();

    assert!(ensure_worktree_absent(&tx.state(), &live).is_err());
    assert!(ensure_worktree_absent(&tx.state(), &WorktreeId::generate()).is_ok());
}

#[test]
fn a_removed_worktree_keeps_its_number_for_its_restore() {
    use crate::worktree_removals::records::{RemovedWorktree, RemovedWorktreeWriter};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let removed: RemovedWorktree = serde_json::from_value(serde_json::json!({
        "worktree_id": "gone", "number": 1, "repository_id": "repo", "checkpoint": 3,
        "branch": "topic", "removed_at": 20, "expires_at": 200,
    }))
    .unwrap();
    tx.put(&RemovedWorktreeWriter::new(), removed);

    let restored = worktree_number(&tx.state(), &WorktreeId::from("gone".to_owned()));
    let other = worktree_number(&tx.state(), &WorktreeId::generate());

    assert_eq!(
        (restored, other),
        (WorktreeNumber::new(1), WorktreeNumber::new(2))
    );
}
