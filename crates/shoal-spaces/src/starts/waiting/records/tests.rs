use serde_json::json;

use super::*;

/// Waiting preparations' steps, which take every part of their shape.
fn steps() -> serde_json::Value {
    json!([
        {
            "setup": true, "post_setup": true, "pr": "12",
            "agent": {
                "agent": "claude", "prompt": "Fix it", "mode": "worker",
                "narrowing": {
                    "issue_open": "propose", "pr_open": "gate",
                    "issue_other_repositories": "deny", "merge": "direct", "push": "deny",
                    "api_writes": "deny", "daemon": "propose", "admin": "direct",
                    "skip_queue": "deny", "user_holds": "propose", "notifications": "deny",
                    "decide": "direct", "ci_approve": "direct", "pr_review": "propose",
                    "triggers": "deny", "read_any_space": "deny", "control_any_space": "propose",
                },
                "model": {"model": "opus", "effort": "high"}, "args": ["--verbose"],
                "fork": "s1",
                "issue": {"url": "https://forge.example/team/repo/issues/3", "title": "Fix it",
                    "labels": ["bug"]},
                "run": "https://forge.example/team/repo/actions/runs/6",
                "env": {"CI": "1"}, "now": true, "here": true, "replace": true,
                "source": {"kind": "trigger", "name": "nightly"},
            },
        },
        {
            "setup": false, "post_setup": false,
            "pr": "https://forge.example/team/repo/pulls/4",
            "waiting": {
                "agent": "codex", "prompt": null,
                "narrowing": {"issue_open": "gate", "issue_other_repositories": "propose",
                    "push": "propose", "notifications": "direct"},
                "model": {"model": "gpt"},
                "issue": {"url": "https://forge.example/team/repo/issues/5", "title": "Other"},
                "source": {"kind": "manual"},
            },
        },
        {
            "setup": true, "post_setup": false,
            "agent": {"agent": "codex", "prompt": null, "model": {"effort": "low"},
                "narrowing": {"issue_open": "direct", "issue_other_repositories": "gate",
                    "push": "gate"}},
            "waiting": {"agent": "claude", "prompt": null,
                "narrowing": {"issue_other_repositories": "direct", "push": "direct"}},
        },
        {
            "setup": true, "post_setup": true,
            "agent": {"agent": "claude", "prompt": null},
            "waiting": {"agent": "claude", "prompt": null,
                "narrowing": {"merge": "propose", "issue_open": "deny"}},
        },
        {
            "setup": true, "post_setup": true,
            "agent": {"agent": "claude", "prompt": null},
            "waiting": {"agent": "claude", "prompt": null},
        },
    ])
}

/// Waiting preparations as their records keep them, one for each shape
/// of their steps, with each environment, scope and wait.
pub(super) fn waiting() -> Vec<StoredPreparation> {
    let extras = [
        json!({"env": {"CI": "1"}, "scope_space_id": "work-1", "for_agent": true,
            "waits": {"for": "blockers", "blocked_by": ["api", "#12"]}}),
        json!({"env": {}, "waits": {"for": "disk"}}),
        json!({"waits": {"for": "stopped"}}),
        json!({"waits": {"for": "base", "space": "api"}}),
        json!({"waits": {"for": "disk"}}),
    ];
    let steps = steps().as_array().unwrap().clone();
    (steps.into_iter().zip(extras).enumerate())
        .map(|(index, (steps, mut waiting))| {
            waiting["workspace_id"] = json!(format!("work-{index}"));
            waiting["steps"] = steps;
            serde_json::from_value(waiting).unwrap()
        })
        .collect()
}
