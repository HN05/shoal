use anyhow::Result;
use serde_json::{Value, json};
use shoal_protocol::approvals::ApprovalRequest;

use super::{COMMIT, OTHER_COMMIT, OTHER_SPACE, REPOSITORY, SPACE, with};
use crate::{cli::leaf::tests::decoded, client::output::approvals::Approvals};

pub(in crate::cli::leaf::tests) fn shown() -> Result<Vec<Approvals>> {
    let requests = requests()?;
    Ok(vec![requests[0].clone().into(), requests.into()])
}

pub(in crate::cli::leaf::tests) fn requests() -> Result<Vec<ApprovalRequest>> {
    decoded(vec![
        request(
            1,
            &format!("resource/repo/{REPOSITORY}/devices"),
            json!({
                "repository": {"id": REPOSITORY, "path": "/src/shoal"},
                "definition": {"capacity": 2, "reason": "Two phones", "resources": {
                    "iphone": resource(json!({"repo": "shoal"})),
                }},
                "member": "iphone",
                "mode": "permit",
            }),
            json!({
                "key": "a1b2",
                "space_removed": true,
                "repository_id": REPOSITORY,
                "routed": true,
                "decider": OTHER_SPACE,
                "url": "https://git.example.com/owner/repo/issues/12",
                "warnings": ["Attached no files"],
                "operation": "op-1",
                "gate": {"state": "deciding"},
                "status": "approved",
                "decided_at": 1795900060,
            }),
        ),
        request(
            2,
            "resource/global/builds",
            json!({
                "definition": {"capacity": 1, "reason": null, "resources": {
                    "lock": resource(json!({"kind": "rwlock"})),
                    "checkout": resource(json!({"kind": "repo"})),
                }},
                "member": "lock",
                "mode": "read",
            }),
            json!({"status": "denied"}),
        ),
        request(
            3,
            "resource/global/builds",
            json!({
                "definition": {"capacity": 1, "reason": null, "resources": {}},
                "member": "lock",
                "mode": "write",
            }),
            json!({"gate": {"state": "allowed"}, "decidable": true}),
        ),
        request(
            4,
            "port/web",
            json!({"env": "PORT", "on_conflict": "auto", "preferred": 8080, "range": [8000, 9000]}),
            json!({
                "status": "outdated",
                "gate": {"state": "unapplied", "error": "the port is taken"},
            }),
        ),
        request(
            5,
            "port/api",
            json!({
                "env": "API_PORT",
                "on_conflict": "suggest",
                "preferred": null,
                "range": [9000, 9100],
            }),
            json!({
                "status": "withdrawn",
                "lifetime": "workspace",
                "gate": {"state": "unjudged", "reason": "the space is gone"},
            }),
        ),
        request(
            6,
            "simulator",
            json!({"clean": false, "profile": {
                "approval_lifetime": "workspace",
                "device": "iPhone 16",
                "requires_approval": true,
                "runtime": "iOS 18.2",
            }}),
            json!({"gate": {"state": "escalated", "reason": "it erases data", "rule": "clean"}}),
        ),
        secret(7, json!({"tools": ["gh"], "value": "literal"})),
        secret(8, json!({"tools": ["gh"], "value": {"env": "GH_TOKEN"}})),
        secret(
            9,
            json!({"tools": [], "value": {"cmd": ["pass", "gh"], "on": "macos"}}),
        ),
        secret(10, json!({"tools": [], "value": {"cmd": ["pass", "gh"]}})),
        request(
            11,
            "merge",
            json!({
                "branch": "fix-login",
                "head": COMMIT,
                "method": "squash",
                "message": "Fix login",
                "push": {"reference": "main", "remote": "origin"},
                "unpushed": OTHER_COMMIT,
                "changed_on_both_sides": ["migrations/0042.sql"],
            }),
            json!({}),
        ),
        merge(12, "rebase"),
        merge(13, "merge"),
        request(
            14,
            "unmerge",
            json!({"merge": 4, "branch": "main", "source": COMMIT, "result": OTHER_COMMIT}),
            json!({}),
        ),
        request(
            15,
            "issue_open",
            json!({
                "agent": "claude",
                "blockers": ["20", "https://git.example.com/owner/repo/pulls/30"],
                "duplicates": [
                    {"attachments": [{"alt": null, "path": "log.txt"}], "body": "Same failure"},
                    {"body": "Seen on main"},
                ],
                "follow_up": edit(),
                "issue": new_issue(),
                "link": true,
                "repository": "owner/repo",
                "workspace": {"branch": "fix-login", "commit": COMMIT},
            }),
            json!({}),
        ),
        request(
            16,
            "issue_open",
            json!({"issue": new_issue(), "link": false}),
            json!({}),
        ),
        request(
            17,
            "pr_open",
            json!({
                "agent": "codex",
                "branch": "fix-login",
                "commit": COMMIT,
                "follow_up": with(edit(), json!({"base": "main", "milestone": "clear"})),
                "pull": with(new_pull(), json!({"head_repository": "fork/repo"})),
                "push": {
                    "agent": "codex",
                    "commit": COMMIT,
                    "destination": "fix-login",
                    "remote": "origin",
                    "replaces": OTHER_COMMIT,
                    "url": "https://git.example.com/owner/repo",
                },
            }),
            json!({}),
        ),
        request(
            18,
            "pr_open",
            json!({"branch": "fix-login", "commit": COMMIT, "pull": new_pull()}),
            json!({}),
        ),
        request(
            19,
            "push",
            json!({"destination": "fix-login", "remote": "origin", "source": "fix-login"}),
            json!({}),
        ),
        request(20, "hold/review", json!({"hold": "review"}), json!({})),
        request(
            21,
            "action/admin",
            json!({"action": "admin", "repository": REPOSITORY}),
            json!({}),
        ),
        request(22, "action/admin", json!({"action": "admin"}), json!({})),
        request(
            23,
            "action/control_any_space",
            json!({"action": "shoal stop 4, reaching space 4", "space": OTHER_SPACE}),
            json!({}),
        ),
        request(
            24,
            "action/control_any_space",
            json!({"action": "shoal worktree write, reaching worktree 2", "worktree": "w2"}),
            json!({}),
        ),
        request(
            25,
            "action/skills",
            json!({
                "action": "add skill notes to source mac (sha256 0123456789abcdef)",
                "detail": "diff --git a/notes/SKILL.md b/notes/SKILL.md\n+Take notes\n",
            }),
            json!({}),
        ),
        request(26, "label", created_label(), json!({"name": "area/quay"})),
        request(27, "label", edited_label(), json!({"name": "type/bug"})),
        request(28, "label", deleted_label(), json!({"name": "type/bug"})),
    ])
}

fn deleted_label() -> Value {
    json!({
        "repository": "https://git.example.com/owner/repo",
        "change": {"delete": {
            "label": {"id": 4, "label": {"name": "type/bug", "description": "Something is broken",
                "color": "#d73a4a", "exclusive": false, "source": "repository"}},
            "uses": {"open_issues": 3, "open_prs": 1},
        }},
        "agent": "claude",
    })
}

fn created_label() -> Value {
    json!({
        "repository": "https://git.example.com/owner/repo",
        "change": {"create": {"name": "area/quay", "color": "ededed", "description": "",
            "exclusive": null}},
        "result": {"name": "area/quay", "description": "", "color": "#ededed",
            "exclusive": false, "source": "repository"},
        "agent": "claude",
    })
}

fn edited_label() -> Value {
    let current = json!({"name": "type/bug", "description": "Something is broken",
        "color": "#d73a4a", "exclusive": false, "source": "inherited"});
    json!({
        "repository": "https://git.example.com/owner/repo",
        "change": {"edit": {
            "current": {"id": 4, "label": current},
            "edit": {"name": "type/defect", "color": "b60205", "description": "",
                "exclusive": true},
        }},
        "result": {"name": "type/defect", "description": "", "color": "#b60205",
            "exclusive": true, "source": "repository"},
    })
}

fn request(item: u32, target: &str, specification: Value, fields: Value) -> Value {
    let request = json!({
        "number": format!("3.{item}"),
        "space_number": 3,
        "item": item,
        "space_id": SPACE,
        "space": "Fix login",
        "target": target,
        "name": target,
        "specification": specification,
        "lifetime": "lease",
        "reason": "Run the UI tests",
        "status": "pending",
        "created_at": 1795900000,
        "decided_at": null,
        "active": true,
    });
    with(request, fields)
}

fn resource(fields: Value) -> Value {
    let resource = json!({
        "approval_lifetime": "lease",
        "capacity": 1,
        "kind": "semaphore",
        "reason": null,
        "requires_approval": true,
    });
    with(resource, fields)
}

fn secret(item: u32, specification: Value) -> Value {
    request(item, "secret/token", specification, json!({}))
}

fn merge(item: u32, method: &str) -> Value {
    let specification = json!({"branch": "fix-login", "head": COMMIT, "method": method});
    request(item, "merge", specification, json!({}))
}

fn new_issue() -> Value {
    json!({
        "assignees": [],
        "attachments": [],
        "body": "Login fails on Safari.",
        "labels": ["type/bug"],
        "milestone": null,
        "title": "Fix login",
    })
}

fn new_pull() -> Value {
    json!({
        "assignees": [],
        "attachments": [],
        "base": "main",
        "body": "Closes #12",
        "draft": false,
        "head": "fix-login",
        "labels": [],
        "milestone": null,
        "reviewers": [],
        "title": "Fix login",
    })
}

fn edit() -> Value {
    json!({
        "add_assignees": ["agent"],
        "add_labels": [],
        "add_reviewers": [],
        "attachments": [{"alt": "Screenshot", "path": "shot.png"}],
        "base": null,
        "body": null,
        "draft": null,
        "milestone": {"set": "v1"},
        "remove_assignees": [],
        "remove_labels": [],
        "remove_reviewers": [],
        "title": null,
    })
}
