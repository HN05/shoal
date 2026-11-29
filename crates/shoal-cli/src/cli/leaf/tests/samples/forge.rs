//! What `shoal forge` and `shoal repo labels` print: the forge's
//! capabilities and reactions, an API response, a download and the labels.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::forge::{
    capability::Capabilities, conventions::labels::Label,
    items::reaction::allowed::AllowedReactions,
};
use crate::client::output::{download::Written, forge::ApiResponse};

pub(in crate::cli::leaf::tests) fn capabilities() -> Result<Vec<Capabilities>> {
    decoded(vec![
        json!({
            "capabilities": [
                {
                    "capability": "resolve_threads",
                    "hint": "hint 0",
                    "supported": true,
                },
                {"capability": "rerun_jobs", "supported": false},
                {
                    "capability": "cancel_jobs",
                    "hint": "hint 2",
                    "supported": true,
                },
                {"capability": "start_runs", "supported": false},
                {
                    "capability": "read_runs",
                    "hint": "hint 4",
                    "supported": true,
                },
                {"capability": "read_job_logs", "supported": false},
                {
                    "capability": "approve_runs",
                    "hint": "hint 6",
                    "supported": true,
                },
                {"capability": "reopen_prs", "supported": false},
            ],
            "forge": "forge 0",
        }),
        json!({
            "capabilities": [
                {"capability": "labels", "supported": false},
                {
                    "capability": "issue_assignees",
                    "hint": "hint 2",
                    "supported": true,
                },
                {"capability": "pr_assignees", "supported": false},
                {
                    "capability": "issue_milestones",
                    "hint": "hint 4",
                    "supported": true,
                },
                {"capability": "pr_milestones", "supported": false},
                {
                    "capability": "draft_prs",
                    "hint": "hint 6",
                    "supported": true,
                },
                {"capability": "attachments", "supported": false},
                {
                    "capability": "downloads",
                    "hint": "hint 8",
                    "supported": true,
                },
            ],
            "forge": "forge 1",
        }),
        json!({
            "capabilities": [
                {
                    "capability": "merge_commit",
                    "hint": "hint 2",
                    "supported": true,
                },
                {"capability": "rebase_merge", "supported": false},
                {
                    "capability": "squash_merge",
                    "hint": "hint 4",
                    "supported": true,
                },
                {"capability": "auto_merge", "supported": false},
                {
                    "capability": "merge_at_head",
                    "hint": "hint 6",
                    "supported": true,
                },
                {"capability": "auto_merge_at_head", "supported": false},
                {
                    "capability": "update_by_merge",
                    "hint": "hint 8",
                    "supported": true,
                },
                {"capability": "update_by_rebase", "supported": false},
            ],
            "forge": "forge 2",
        }),
        json!({
            "capabilities": [
                {"capability": "fork_prs", "supported": false},
                {"capability": "forks", "hint": "hint 4", "supported": true},
                {"capability": "line_comments", "supported": false},
                {
                    "capability": "approve_prs",
                    "hint": "hint 6",
                    "supported": true,
                },
                {"capability": "request_changes", "supported": false},
                {
                    "capability": "reactions",
                    "hint": "hint 8",
                    "supported": true,
                },
                {"capability": "revert_prs", "supported": false},
                {
                    "capability": "run_jobs",
                    "hint": "hint 10",
                    "supported": true,
                },
            ],
            "forge": "forge 3",
        }),
        json!({
            "capabilities": [
                {
                    "capability": "meaning_search",
                    "hint": "hint 4",
                    "supported": true,
                },
            ],
            "forge": "forge 4",
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn reactions() -> Result<Vec<AllowedReactions>> {
    decoded(vec![
        json!({"accepts_other_names": true, "names": ["names 0"]}),
    ])
}

pub(in crate::cli::leaf::tests) fn responses() -> Result<Vec<ApiResponse>> {
    decoded(vec![
        json!({"number": 14, "title": "Fix login", "labels": [{"name": "area/cli"}]}),
        json!([{"id": 7, "state": "open"}]),
    ])
}

pub(in crate::cli::leaf::tests) fn written() -> Result<Vec<Written>> {
    decoded(vec![json!({
        "bytes": 3,
        "content_type": "content_type 0",
        "path": "/home/user/src/repo-0/path",
    })])
}

pub(in crate::cli::leaf::tests) fn labels() -> Result<Vec<Vec<Label>>> {
    decoded(vec![json!([
        {
            "description": "description 0",
            "exclusive": true,
            "name": "fix-login",
        },
    ])])
}
