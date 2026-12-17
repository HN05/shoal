use serde_json::json;
use shoal_protocol::config::permissions::{PermissionKey, Permissions, PermissionsConfig};

use super::*;

/// Waiting preparations' steps, which take every part of their shape.
pub(crate) fn steps() -> serde_json::Value {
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
                    "triggers": "deny", "skills": "propose", "labels": "deny", "read_any_space": "deny",
                    "control_any_space": "propose", "agent_tool_calls": "gate",
                    "read_store": "propose",
                },
                "model": {"model": "opus", "effort": "high"}, "args": ["--verbose"],
                "fork": "s1",
                "issue": {"url": "https://forge.example/team/repo/issues/3", "title": "Fix it",
                    "labels": ["bug"]},
                "run": "https://forge.example/team/repo/actions/runs/6",
                "env": {"CI": "1"}, "now": true, "here": true, "replace": true,
                "source": {"kind": "trigger", "name": "nightly", "firing": "nightly"},
            },
        },
        {
            "setup": false, "post_setup": false,
            "pr": "https://forge.example/team/repo/pulls/4",
            "waiting": {
                "agent": "codex", "prompt": null,
                "narrowing": {"issue_open": "gate", "issue_other_repositories": "propose",
                    "push": "propose", "notifications": "direct", "agent_tool_calls": "propose"},
                "model": {"model": "gpt"},
                "issue": {"url": "https://forge.example/team/repo/issues/5", "title": "Other"},
                "source": {"kind": "manual"},
            },
        },
        {
            "setup": true, "post_setup": false,
            "agent": {"agent": "codex", "prompt": null, "model": {"effort": "low"},
                "narrowing": {"issue_open": "direct", "issue_other_repositories": "gate",
                    "push": "gate", "agent_tool_calls": "direct"}},
            "waiting": {"agent": "claude", "prompt": null,
                "narrowing": {"issue_other_repositories": "direct", "push": "direct"}},
        },
        {
            "setup": true, "post_setup": true,
            "agent": {"agent": "claude", "prompt": null},
            "waiting": {"agent": "claude", "prompt": null,
                "narrowing": {"merge": "propose", "issue_open": "deny",
                    "agent_tool_calls": "deny"}},
        },
        {
            "setup": true, "post_setup": true,
            "agent": {"agent": "claude", "prompt": null},
            "waiting": {"agent": "claude", "prompt": null},
        },
    ])
}

/// Waiting preparations as their records keep them, one for each shape
/// of their steps, with each environment, scope and wait, then those in
/// the scope of a space another machine runs, then one that waits for the
/// space it copies.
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
    let elsewhere = vouched().map(|vouched| {
        let steps = json!({"setup": true, "post_setup": true,
            "agent": {"agent": "claude", "prompt": null}});
        let waiting = json!({"scope_space_id": "hub-space", "vouched": vouched,
            "for_agent": true, "waits": {"for": "blockers", "blocked_by": ["api"]}});
        (steps, waiting)
    });
    let copying = json!({"setup": true, "post_setup": true,
        "agent": {"agent": "claude", "prompt": null}});
    let copying = (copying, json!({"waits": {"for": "copy", "space": "api"}}));
    (steps
        .into_iter()
        .zip(extras)
        .chain(elsewhere)
        .chain([copying])
        .enumerate())
    .map(|(index, (steps, mut waiting))| {
        waiting["workspace_id"] = json!(format!("work-{index}"));
        waiting["worktree_id"] = json!(format!("work-{index}"));
        waiting["steps"] = steps;
        serde_json::from_value(waiting).unwrap()
    })
    .collect()
}

/// What another machine vouched for a space it runs: a grant of each
/// permission key, then of spaces and none, across each shape of its agent
/// and its other fields. The grants of the keys later migrations added come
/// last, in their migrations' order, after the samples the migration sample
/// made before those keys.
pub(crate) fn vouched() -> impl Iterator<Item = serde_json::Value> {
    let newest = [
        PermissionKey::AgentToolCalls,
        PermissionKey::ReadStore,
        PermissionKey::Labels,
    ];
    let grants = (PermissionKey::ALL.iter())
        .filter(move |key| !newest.contains(key))
        .map(|key| Some(json!({"key": key})))
        .chain([
            Some(json!({"read": ["work-0"], "control": ["work-1"],
                "read_worktrees": ["tree-0"], "control_worktrees": ["tree-1"]})),
            None,
        ])
        .chain(newest.map(|key| Some(json!({"key": key}))));
    let agents = [
        None,
        Some(json!({"kind": "user"})),
        Some(json!({"kind": "agent", "agent": "claude", "execution": "e1", "session": "s1"})),
        Some(json!({"kind": "agent", "agent": "codex", "execution": "e2"})),
    ];
    (grants.zip(agents.into_iter().cycle()).enumerate()).map(|(index, (granted, agent))| {
        let mut vouched = json!({"space": "hub-space", "reads_every_space": index % 2 == 0,
            "controls_every_space": index % 2 == 1, "permissions": permissions(),
            "priority": 50});
        if let Some(granted) = granted {
            vouched["granted"] = granted;
        }
        if let Some(agent) = agent {
            vouched["agent"] = agent;
        }
        if index == 1 {
            vouched["read_only"] = json!(true);
            vouched["chat_modes"] =
                json!([{"mode": "worker", "given": {"push": "deny"}}, {"given": {}}]);
        }
        vouched
    })
}

/// Permissions that take each source in turn, by their keys' order, but
/// for `skills`, `agent_tool_calls`, `read_store` and `labels`, which keep
/// the values the migrations that add them give older records.
fn permissions() -> serde_json::Value {
    let mut permissions =
        serde_json::to_value(Permissions::of_mode(PermissionsConfig::ROOT)).unwrap();
    let added = [
        PermissionKey::AgentToolCalls,
        PermissionKey::ReadStore,
        PermissionKey::Labels,
    ]
    .map(PermissionKey::as_str);
    let mut keys: Vec<_> = (permissions.as_object().unwrap().keys())
        .filter(|key| !added.contains(&key.as_str()))
        .cloned()
        .collect();
    keys.sort();
    let sources = ["given", "mode", "parent"].into_iter().cycle();
    for (key, source) in keys.iter().zip(sources) {
        permissions[key]["from"] = json!(source);
    }
    // The values spaces migrations 32, 38, 42 and 43 gave the rows that
    // lacked the keys.
    permissions["skills"] = json!({"from": "mode", "value": "deny"});
    permissions["agent_tool_calls"] = json!({"from": "mode", "value": "direct"});
    permissions["read_store"] = json!({"from": "mode", "value": "deny"});
    permissions["labels"] = json!({"from": "mode", "value": "deny"});
    permissions
}

#[test]
fn only_the_steps_whose_agent_a_firing_launched_name_it() {
    let steps: Vec<StoredSteps> = serde_json::from_value(steps()).unwrap();
    let nightly = FiringId::from("nightly");
    let launched: Vec<bool> = (steps.iter())
        .map(|steps| steps.launched_from(&nightly))
        .collect();
    assert_eq!(launched, [true, false, false, false, false]);
    assert!(!steps[0].launched_from(&FiringId::from("other")));
}
