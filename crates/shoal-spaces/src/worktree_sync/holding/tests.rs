use super::*;

#[test]
fn a_recorded_ref_names_its_worktree_and_record() {
    let worktree = WorktreeId::from("5f0c1d2e");

    for record in [Record::Home, Record::Replica] {
        let reference = recorded(&worktree, record);
        assert_eq!(recorded_by(&reference), Some((worktree.clone(), record)));
    }
    assert_eq!(recorded_by("refs/shoal/sync/5f0c1d2e/other"), None);
    assert_eq!(recorded_by("refs/shoal/kept/files/5f0c1d2e/1"), None);
}
