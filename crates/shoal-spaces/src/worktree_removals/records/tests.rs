use super::*;

pub(super) fn samples() -> Vec<RemovedWorktree> {
    let samples = serde_json::json!([
        {"worktree_id": "work", "number": 12, "repository_id": "repo", "checkpoint": 3,
            "labels": ["benchmark"],
            "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
            "branch": "topic", "builds_on": 7, "setup_skipped": true,
            "accesses": [
                {"space_id": "worker", "access": "write", "hold": {}},
                {"space_id": "reader", "access": "read"},
                {"space_id": "reviewer", "access": "read", "hold": {"reason": "reviews it"}},
            ],
            "worker": {"space_id": "worker", "mode": "worker"}, "removed_at": 20, "expires_at": 200},
        {"worktree_id": "pr", "number": 13, "repository_id": "repo", "checkpoint": 4,
            "base": {"commit": "c".repeat(40)},
            "at": {"commit": "d".repeat(40), "made_for": {"pr": 7}},
            "worker": {"space_id": "reviewer"}, "removed_at": 21, "expires_at": 201},
        {"worktree_id": "tag", "number": 14, "repository_id": "repo", "checkpoint": 5,
            "at": {"commit": "d".repeat(40), "made_for": {"ref": "v1.0"}},
            "removed_at": 22, "expires_at": 202},
        {"worktree_id": "detached", "number": 15, "repository_id": "repo", "checkpoint": 6,
            "at": {"commit": "d".repeat(40)}, "removed_at": 23, "expires_at": 203},
    ]);
    serde_json::from_value(samples).unwrap()
}

#[test]
fn giving_a_record_back_restores_the_accesses_of_spaces_still_here_and_the_pr_built_on() {
    use shoal_store::test_support::{migrated_with, seeds, write_with};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = seeds::ready_workspace(&tx, "repo", "work", "topic").unwrap();
    let worktree = workspace.repository.worktree.id.clone();
    seeds::bare_space(&tx, &SpaceId::from("reader".to_owned())).unwrap();
    let removed: RemovedWorktree = serde_json::from_value(serde_json::json!({
        "worktree_id": worktree, "number": 12, "repository_id": "repo", "checkpoint": 3,
        "branch": "topic", "builds_on": 7,
        "accesses": [
            {"space_id": "reader", "access": "read"},
            {"space_id": "gone", "access": "write", "hold": {}},
        ],
        "removed_at": 20, "expires_at": 200,
    }))
    .unwrap();
    tx.put(&RemovedWorktreeWriter::new(), removed);

    give_back(&tx, &worktree);

    let state = tx.state();
    let given: Vec<_> = (crate::accesses::records::accessors(&state, &worktree).into_iter())
        .filter(|access| access.space.as_str() != workspace.id.as_str())
        .map(|access| (access.space.to_string(), access.access, access.hold))
        .collect();
    assert_eq!(given, [("reader".to_owned(), Access::Read, false)]);
    let row = shoal_store::spaces::worktree_row(&state, &worktree).unwrap();
    assert_eq!(row.builds_on, Some(PullNumber::new(7)));
    assert!(read(&state, &worktree).is_none());
}
