use super::*;

pub(super) fn samples() -> Vec<RemovedWorktree> {
    let samples = serde_json::json!([
        {"worktree_id": "work", "number": 12, "repository_id": "repo", "checkpoint": 3,
            "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
            "branch": "topic", "builds_on": 7, "setup_skipped": true,
            "accesses": [
                {"space_id": "worker", "access": "write", "hold": true},
                {"space_id": "reader", "access": "read"},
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
