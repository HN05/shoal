use super::*;

fn worktree(id: &str) -> WorktreeId {
    WorktreeId::from(id.to_owned())
}

#[test]
fn the_home_sends_a_snapshot_to_a_machine_without_a_replica() {
    let held = [worktree("other")];
    assert_eq!(sent(&worktree("work"), &held), Sent::Snapshot);
}

#[test]
fn a_machine_with_a_replica_reaches_it_without_a_new_snapshot() {
    let held = [worktree("other"), worktree("work")];
    assert_eq!(sent(&worktree("work"), &held), Sent::Held);
}

#[test]
fn a_home_stays_only_while_a_space_holds_it_and_a_replica_while_any_has_access() {
    let access = |hold| SpaceAccess {
        space: "reader".to_owned().into(),
        access: shoal_protocol::model::Access::Read,
        hold,
    };
    assert!(!WorktreeCopy::Home.kept_by(&access(false)));
    assert!(WorktreeCopy::Home.kept_by(&access(true)));
    assert!(WorktreeCopy::Replica.kept_by(&access(false)));
}

#[test]
fn the_home_forgets_the_replicas_a_machine_no_longer_holds() {
    let listed = [worktree("gone"), worktree("kept")];
    let held = [worktree("kept"), worktree("other")];
    assert_eq!(forgotten(&listed, &held), [worktree("gone")]);
}

#[test]
fn only_a_writer_prepares_a_home_and_any_space_with_access_a_replica() {
    use shoal_protocol::model::Access;
    assert!(WorktreeCopy::Home.prepared_with(Access::Write));
    assert!(!WorktreeCopy::Home.prepared_with(Access::Read));
    assert!(WorktreeCopy::Replica.prepared_with(Access::Read));
}
