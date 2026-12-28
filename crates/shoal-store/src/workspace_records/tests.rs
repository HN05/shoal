use super::*;

pub(super) fn workspaces() -> Vec<StoredWorkspace> {
    vec![
        StoredWorkspace::default(),
        StoredWorkspace {
            labels: Default::default(),
            error: Some("setup failed".to_owned()),
            observed_branch: Some(BranchName::from("topic-1")),
            lifecycle_generation: 3,
            active_at: Some(UnixTime::from_seconds(5)),
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: Some(CheckpointNumber::new(2)),
                starting_checkpoint: CheckpointNumber::new(1),
                index: "c".repeat(40),
            }),
            removal_directory: None,
        },
        StoredWorkspace {
            labels: ["ios".to_owned()].into(),
            error: None,
            observed_branch: Some(BranchName::from("topic-2")),
            lifecycle_generation: 0,
            active_at: None,
            copy: Some(StoredCopy {
                from: SpaceId::from("source"),
                checkpoint: None,
                starting_checkpoint: CheckpointNumber::new(3),
                index: String::new(),
            }),
            removal_directory: None,
        },
        StoredWorkspace {
            removal_directory: Some("1:2".to_owned()),
            ..StoredWorkspace::default()
        },
    ]
}

pub(super) fn workspace_rows() -> Vec<WorkspaceRow> {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let c = "c".repeat(40);
    let d = "d".repeat(40);
    serde_json::from_value(serde_json::json!([
        {"id": "work", "repository_id": "repo", "path": "/work/0", "worktree_number": 1, "state": "ready",
            "head": {"branch": "topic"},
            "checkout": {"created": {"base": {"commit": a, "reference": "refs/heads/main"},
                "git_dir": "/git/0"}},
            "labels": ["ios"], "setup_finished": true},
        {"id": "pinned", "repository_id": "repo", "path": "/work/1", "worktree_number": 2, "state": "failed",
            "head": {"commit": {"commit": b, "made_for": {"ref": "v1"}}},
            "checkout": {"created": {"base": {"commit": b}, "git_dir": "/git/1"}},
            "error": "setup failed", "lifecycle_generation": 2},
        {"id": "review", "repository_id": "repo", "path": "/work/2", "worktree_number": 3, "state": "ready",
            "head": {"commit": {"commit": c, "made_for": {"pr": 7}}},
            "checkout": {"created": {"base": {"commit": c}, "git_dir": "/git/2"}},
            "setup_skipped": true},
        {"id": "new", "repository_id": "repo", "path": "/work/3", "worktree_number": 4, "state": "preparing",
            "head": {"branch": "fresh"}, "checkout": {"pending": {}}},
        {"id": "planned", "repository_id": "repo", "path": "/work/5", "worktree_number": 6, "state": "preparing",
            "head": {"commit": {"commit": d}},
            "checkout": {"pending": {"base": {"commit": d}, "git_dir": "/git/5"}}},
        {"id": "stacked", "repository_id": "repo", "path": "/work/4", "worktree_number": 5, "state": "ready",
            "head": {"branch": "next"},
            "checkout": {"created": {"base": {"commit": d}, "git_dir": "/git/4"}},
            "base_worktree_id": "work", "builds_on": 12, "observed_branch": "next",
            "active_at": 9},
        {"id": "copy", "repository_id": "repo", "path": "/work/6", "worktree_number": 7, "state": "stopping",
            "head": {"branch": "copy"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/6"}},
            "copy": {"from": "work", "checkpoint": 2, "starting_checkpoint": 1,
                "index": "e".repeat(40)}},
        {"id": "gone", "repository_id": "repo", "path": "/work/7", "worktree_number": 8, "state": "removing",
            "head": {"branch": "gone"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/7"}},
            "removal_directory": "1:2", "copy": {"from": "work", "starting_checkpoint": 3}},
        {"id": "checked", "repository_id": "repo", "path": "/work/8", "worktree_number": 9, "state": "reconciling",
            "head": {"branch": "checked"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/8"}}},
        {"id": "restored", "repository_id": "repo", "path": "/work/9", "worktree_number": 10, "state": "restoring",
            "head": {"branch": "restored"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/9"}}},
        {"id": "updated", "repository_id": "repo", "path": "/work/10", "worktree_number": 11, "state": "updating",
            "head": {"branch": "updated"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/10"}}},
        // Restacked after its base merged, before it rebased.
        {"id": "restacked", "repository_id": "repo", "path": "/work/11", "worktree_number": 12,
            "state": "ready", "head": {"branch": "restacked"},
            "checkout": {"created": {"base": {"commit": a, "reference": "refs/remotes/origin/main",
                "merged_head": b}, "git_dir": "/git/11"}}},
        // Another space keeps it while the space that works there goes.
        {"id": "kept", "repository_id": "repo", "path": "/work/12", "worktree_number": 13,
            "state": "stopping", "head": {"branch": "kept"},
            "checkout": {"created": {"base": {"commit": a}, "git_dir": "/git/12"}},
            "lifecycle_generation": 1, "returns_to": "ready"},
    ]))
    .unwrap()
}
