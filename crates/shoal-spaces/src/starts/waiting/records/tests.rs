use serde_json::json;

use super::*;

/// Waiting preparations' steps, which take every part of their shape.
pub(super) fn steps() -> Vec<StoredSteps> {
    let samples = json!([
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
                    "triggers": "deny", "control_any_space": "propose",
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
    ]);
    serde_json::from_value(samples).unwrap()
}

/// What preparations wait for, which takes every part of its shape.
pub(super) fn waits() -> Vec<StoredWait> {
    let samples = json!([
        {"for": "blockers", "blocked_by": ["api", "#12"]},
        {"for": "disk"},
        {"for": "stopped"},
        {"for": "base", "space": "api"},
    ]);
    serde_json::from_value(samples).unwrap()
}
