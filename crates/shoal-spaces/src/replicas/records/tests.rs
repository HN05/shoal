use super::*;

pub(super) fn replicas() -> Vec<StoredReplica> {
    let replicas = serde_json::json!([
        {
            "worktree_id": "work",
            "home": "desktop",
            "head": "a".repeat(40),
            "branch": "topic",
            "files": "b".repeat(40),
        },
        {"worktree_id": "detached", "home": "desktop", "head": "a".repeat(40), "files": "a".repeat(40)},
        {
            "worktree_id": "synced",
            "home": "desktop",
            "head": "a".repeat(40),
            "files": "a".repeat(40),
            "synced": 4,
        },
        {
            "worktree_id": "gone",
            "home": "desktop",
            "head": "a".repeat(40),
            "files": "a".repeat(40),
            "home_gone": "told_it_stays",
        },
        {
            "worktree_id": "going",
            "home": "desktop",
            "head": "a".repeat(40),
            "files": "a".repeat(40),
            "home_gone": "untold",
        },
        {
            "worktree_id": "leaving",
            "home": "desktop",
            "head": "a".repeat(40),
            "files": "a".repeat(40),
            "home_gone": "asked_to_leave",
        },
    ]);
    serde_json::from_value(replicas).unwrap()
}

pub(super) fn elsewhere() -> Vec<StoredElsewhere> {
    let elsewhere = serde_json::json!([{"worktree_id": "work", "machine": "laptop"}]);
    serde_json::from_value(elsewhere).unwrap()
}

#[test]
fn a_replica_names_its_home_and_the_snapshot_it_was_made_from() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "topic");
    let worktree = workspace.unwrap().repository.worktree.id;
    let home = MemberId::from("desktop".to_owned());
    let replica = StoredReplica {
        home: home.clone(),
        worktree_id: worktree.clone(),
        ..replicas().remove(0)
    };
    record_replica(&tx, replica.clone());

    let state = tx.state();
    assert_eq!(copy_of(&state, &worktree), WorktreeCopy::Replica);
    assert_eq!(super::replica(&state, &worktree), Some(replica));
    assert_eq!(replicas_of(&state, &home), [worktree]);
    assert!(replicas_of(&state, &MemberId::from("server".to_owned())).is_empty());
}

#[test]
fn the_home_forgets_only_the_replica_its_machine_gave_up() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "topic");
    let worktree = workspace.unwrap().repository.worktree.id;
    let [laptop, server] = ["laptop", "server"].map(|name| MemberId::from(name.to_owned()));
    record_elsewhere(&tx, &worktree, &laptop);
    record_elsewhere(&tx, &worktree, &server);

    forget_elsewhere(&tx, &worktree, &laptop);

    assert_eq!(machines_with(&tx.state(), &worktree), [server]);
}

#[test]
fn a_machine_is_listed_with_the_replicas_it_has_of_this_machines_worktrees() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let seeded = |name| shoal_store::test_support::seeds::ready_workspace(&tx, "repo", name, name);
    let [work, other] = ["work", "other"].map(|name| seeded(name).unwrap().repository.worktree.id);
    let [laptop, server] = ["laptop", "server"].map(|name| MemberId::from(name.to_owned()));
    record_elsewhere(&tx, &work, &laptop);
    record_elsewhere(&tx, &other, &server);

    assert_eq!(replicated_on(&tx.state(), &laptop), [work]);
}

#[test]
fn a_replica_keeps_its_snapshot_in_its_own_repository_only() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "topic");
    let workspace = workspace.unwrap();
    let replica = StoredReplica {
        worktree_id: workspace.repository.worktree.id.clone(),
        ..replicas().remove(0)
    };
    record_replica(&tx, replica.clone());

    let state = tx.state();
    assert_eq!(
        snapshots_in(&state, workspace.repository_id()),
        [replica.files]
    );
    assert!(snapshots_in(&state, &RepositoryId::from("other".to_owned())).is_empty());
}
