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
