use anyhow::Result;

use super::*;
use crate::test_support::rows::{check_columns, mapped_rows};

/// What workspaces at a commit were made for, which take every part of its
/// shape.
pub(super) fn made_for() -> Vec<StoredMadeFor> {
    serde_json::from_value(serde_json::json!([{"ref": "v1.0"}, {"pr": 7}])).unwrap()
}

/// Repositories as their rows keep them.
pub(super) fn repositories() -> Vec<StoredRepository> {
    vec![
        StoredRepository {
            source: "https://forge.example/team/app".into(),
            last_used: 3,
            workspaces_dir: "/root/app".into(),
            shared_url: Some("https://forge.example/team/app".into()),
        },
        StoredRepository {
            source: "/checkouts/tool".into(),
            last_used: 1,
            workspaces_dir: "/root/tool".into(),
            shared_url: None,
        },
    ]
}

#[test]
fn repository_and_workspace_mappers_use_named_columns() -> Result<()> {
    let db = mapped_rows()?;
    check_columns(
        &db,
        "repositories",
        REPOSITORY_COLUMNS,
        repository,
        serde_json::json!({
            "id": "repo", "path": "/checkout", "source": "origin", "last_used": 42,
            "name": "project", "workspaces_dir": "/workspaces"
        }),
    )?;
    check_columns(
        &db,
        "spaces JOIN workspaces USING(id)",
        WORKSPACE_COLUMNS,
        workspace,
        serde_json::json!({
            "id": "workspace", "kind": "workspace", "number": 1, "repository_id": "repo",
            "name": "worker", "path": "/work",
            "space_state": {"presence": {"state": "failed"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
            "started_at": 0, "workdir": {"kind": "worktree", "path": "/work",
                        "workspace": {"id": "workspace", "name": "worker", "branch": "feature"}},
            "branch": "feature", "state": "failed", "error": "setup error",
            "checkout": {"state": "created",
                         "base": {"commit": "abc", "reference": "refs/heads/main"},
                         "git_dir": "/git/worktrees/worker"},
            "base_workspace": null, "parent": null, "links": {"issues": [], "prs": [], "opened": [], "related": []},
            "setup_skipped": false, "disposable": false
        }),
    )
}
