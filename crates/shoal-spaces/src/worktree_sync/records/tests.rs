use super::*;

pub(super) fn homes() -> Vec<StoredHome> {
    let homes = serde_json::json!([
        {"worktree_id": "work", "seq": 0, "tree": "c".repeat(40)},
        {
            "worktree_id": "synced",
            "seq": 3,
            "tree": "c".repeat(40),
            "versions": {"src/lib.rs": 3, "README.md": 1},
            "taken": {
                "laptop": {
                    "src/lib.rs": {
                        "change": {
                            "content": {"id": "d".repeat(40), "mode": "regular"},
                            "based_on": 1,
                        },
                        "version": 3,
                    },
                    "old.txt": {"change": {"content": null, "based_on": 0}, "version": 2},
                    "run.sh": {
                        "change": {
                            "content": {"id": "e".repeat(40), "mode": "executable"},
                            "based_on": 0,
                        },
                        "version": 2,
                    },
                    "latest": {
                        "change": {
                            "content": {"id": "f".repeat(40), "mode": "symlink"},
                            "based_on": 1,
                        },
                        "version": 3,
                    },
                },
            },
        },
    ]);
    serde_json::from_value(homes).unwrap()
}

pub(super) fn replicas() -> Vec<StoredReplicaSync> {
    let replicas = serde_json::json!([
        {"worktree_id": "work", "seen": 2, "base": 2, "tree": "c".repeat(40)},
        {
            "worktree_id": "held",
            "seen": 5,
            "base": 2,
            "tree": "c".repeat(40),
            "versions": {"src/lib.rs": 5},
            "held_back": ["README.md"],
            "set_aside": {
                "README.md": {"id": "a".repeat(40), "mode": "regular"},
                "build.sh": {"id": "b".repeat(40), "mode": "executable"},
                "latest": {"id": "d".repeat(40), "mode": "symlink"},
                "gone.txt": null,
            },
        },
    ]);
    serde_json::from_value(replicas).unwrap()
}

#[test]
fn a_file_no_change_set_wrote_is_at_the_version_the_copy_started_from() {
    let [home] = &homes()[1..] else {
        panic!("two homes")
    };
    assert_eq!(home.version_of("src/lib.rs"), 3);
    assert_eq!(home.version_of("Cargo.toml"), 0);
    let [replica] = &replicas()[1..] else {
        panic!("two replicas")
    };
    assert_eq!(replica.version_of("src/lib.rs"), 5);
    assert_eq!(replica.version_of("Cargo.toml"), 2);
}

#[test]
fn a_taken_file_is_no_longer_held_back() {
    let mut replica = replicas().remove(1);
    let file = Synced {
        content: None,
        version: 6,
    };
    replica.take("README.md", &file);
    assert!(replica.held_back.is_empty());
    assert_eq!(replica.version_of("README.md"), 6);
}

#[test]
fn each_worktree_has_one_record_of_each_side() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = shoal_store::test_support::seeds::ready_workspace(&tx, "repo", "work", "topic");
    let worktree = workspace.unwrap().repository.worktree.id;
    let home = StoredHome {
        worktree_id: worktree.clone(),
        ..homes().remove(1)
    };
    let replica = StoredReplicaSync {
        worktree_id: worktree.clone(),
        ..replicas().remove(1)
    };
    record_home(&tx, home.clone());
    record_replica(&tx, replica.clone());
    let later = StoredHome { seq: 4, ..home };
    record_home(&tx, later.clone());

    assert_eq!(super::home(&tx.state(), &worktree), Some(later));
    assert_eq!(super::replica(&tx.state(), &worktree), Some(replica));
}
