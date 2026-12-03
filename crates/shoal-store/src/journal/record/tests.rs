use serde_json::{Value, json};

use super::*;

/// Events as journal rows keep them, which take every part of their shape.
pub(super) fn samples() -> Vec<JournalRecord> {
    let samples = (space_events().into_iter())
        .chain(file_events())
        .chain(shoal_events())
        .collect();
    serde_json::from_value(Value::Array(samples)).unwrap()
}

/// The event of the workspace `fix`, with what only its kind records.
fn workspace(event: Value) -> Value {
    with(
        json!({
            "space_id": "work", "space_kind": "workspace", "path": "/work/fix", "branch": "fix",
            "repository_id": "repo", "name": "fix", "cause": "manual", "error": null,
        }),
        event,
    )
}

/// The event of a chat without a repository or a branch.
fn chat(event: Value) -> Value {
    with(
        json!({
            "space_id": "chat", "space_kind": "chat", "repository_id": null, "name": "talk",
            "cause": null, "error": "it failed",
        }),
        event,
    )
}

/// `base` with the fields of `event`.
fn with(mut base: Value, event: Value) -> Value {
    let (Value::Object(base_fields), Value::Object(fields)) = (&mut base, event) else {
        panic!("events are objects");
    };
    base_fields.extend(fields);
    base
}

fn space_events() -> Vec<Value> {
    let workspace_ref = json!({"id": "base", "name": "base", "branch": "main"});
    let workspace_child = json!({"id": "child", "name": "child", "kind": "workspace",
        "branch": "child"});
    let chat_child = json!({"id": "chat", "name": "talk", "kind": "chat"});
    let mut events = vec![
        workspace(json!({"kind": "created", "base_ref": "refs/heads/main",
            "base_workspace": workspace_ref, "parent": workspace_child})),
        chat(
            json!({"kind": "created", "base_ref": null, "base_workspace": null,
            "parent": null}),
        ),
        workspace(json!({"kind": "base_changed", "base_workspace": workspace_ref})),
        workspace(json!({"kind": "parent_changed", "parent": chat_child})),
        chat(json!({"kind": "review_ready", "review": {"kind": "pr",
            "url": "https://forge.example/team/repo/pulls/12"}})),
        chat(json!({"kind": "review_cleared", "review": {"kind": "issue", "url": null}})),
        workspace(json!({"kind": "converted", "handoff": {
            "from": {"agent": "claude", "session": "s1", "integration": "claude"},
            "to": {"agent": "codex", "integration": "codex"}}})),
        workspace(json!({"kind": "converted", "handoff": null})),
        workspace(json!({"kind": "child_created", "child": workspace_child})),
        workspace(
            json!({"kind": "child_removed", "child": {"id": "other", "name": "other",
            "kind": "workspace"}}),
        ),
        workspace(json!({"kind": "absorbed", "absorb": {"space": chat_child}})),
        workspace(
            json!({"kind": "absorbed_space", "absorb": {"space": workspace_child,
            "carried": ["notes.md"], "children": [chat_child], "files": ["report.md"],
            "links": ["https://forge.example/team/repo/issues/3"], "method": "squash",
            "threads": [{"item": 2, "number": "4.2", "space_number": 4}]}}),
        ),
        workspace(
            json!({"kind": "job_ended", "job": {"name": "rust", "reason": "cancelled",
            "run": "https://forge.example/team/repo/actions/runs/3",
            "stopped": [{"command": "cargo test", "pid": 42}], "omitted": 2}}),
        ),
        workspace(
            json!({"kind": "job_ended", "job": {"name": "docs", "reason": "oom",
            "run": "https://forge.example/team/repo/actions/runs/4", "stopped": []}}),
        ),
        workspace(
            json!({"kind": "command_ran", "command": {"command": {"named": "test"},
            "duration_ms": 1200, "peak": 4096, "whole": true, "oom_killed": true,
            "estimate": {"memory": 4000, "source": "own"}}}),
        ),
        workspace(json!({"kind": "command_ran", "command": {
            "command": {"argv": ["cargo", "build"]}, "duration_ms": 900, "peak": 2048,
            "whole": false}})),
        workspace(json!({"kind": "no_merge_runs", "merge": {"commit": "abc",
            "pr": "https://forge.example/team/repo/pulls/12"}})),
        workspace(json!({"kind": "no_merge_runs", "merge": {"commit": "def"}})),
        workspace(json!({"kind": "ci_cancelled", "cancel": {"commit": "abc",
            "pr": "https://forge.example/team/repo/pulls/12",
            "runs": ["https://forge.example/team/repo/actions/runs/3"]}})),
        workspace(json!({"kind": "progress_changed", "progress": {
        "status": "Reproduced", "current": 1, "updated_at": 1795912801,
        "blockers": [{"kind": "issue", "name": "#3", "reason": "needs a fix",
            "target": "https://forge.example/team/repo/issues/3",
            "lookup_failed": "timed out"}],
        "steps": [
            {"name": "Reproduce", "done": true},
            {"name": "Fix", "done": false, "blockers": [{"kind": "space", "name": "child",
                "reason": "waits for it", "target": "child"}]},
        ]}})),
        chat(
            json!({"kind": "progress_changed", "progress": {"status": null, "current": null,
            "updated_at": 1795912801, "steps": []}}),
        ),
        workspace(json!({"kind": "alert_sent", "alert": {"message": "done", "alerts": [3]}})),
        chat(json!({"kind": "alert_sent", "alert": {"message": "hello"}})),
        workspace(json!({"kind": "agent_state", "agent_state": {"state": null}})),
        workspace(
            json!({"kind": "demo_started", "demo": {"name": "web", "preset": "web",
            "udid": null}}),
        ),
        workspace(
            json!({"kind": "demo_stopped", "demo": {"name": "tui", "preset": null,
            "udid": "D1"}}),
        ),
        workspace(
            json!({"kind": "simulator_acquired", "simulator": {"device": "iPhone 17",
            "name": "shoal-1", "runtime": "iOS 26", "udid": "D1"}}),
        ),
        workspace(
            json!({"kind": "simulator_released", "simulator": {"device": "iPhone 17",
            "name": "shoal-1", "runtime": "iOS 26", "udid": null}}),
        ),
        workspace(json!({"kind": "agent_started", "agent": {"name": "claude",
            "execution_id": "run-1", "exit_code": null, "mode": "worker",
            "source": {"kind": "trigger", "name": "nightly"}}})),
        chat(
            json!({"kind": "agent_exited", "agent": {"name": "codex", "execution_id": null,
            "exit_code": 1, "mode": null, "oom_kills": 2, "cause": null,
            "source": null}}),
        ),
        chat(
            json!({"kind": "restore_failed", "agent": {"name": "claude", "execution_id": "run-3",
            "exit_code": 1, "mode": "worker"}}),
        ),
        workspace(json!({"kind": "agent_started", "agent": {"name": "claude",
            "execution_id": "run-2", "exit_code": null, "mode": null,
            "source": {"kind": "manual"}}})),
        workspace(
            json!({"kind": "thread_opened", "thread": {"item": 1, "name": "Question",
            "number": "4.1", "space_number": 4, "sender": "fix", "text": "Why?",
            "to": "user", "outcome": "answered"}}),
        ),
        workspace(
            json!({"kind": "thread_posted", "thread": {"item": 1, "name": "Question",
            "number": "4.1", "space_number": 4}}),
        ),
        workspace(
            json!({"kind": "thread_forwarded", "thread": {"item": 1, "name": "Question",
            "number": "4.1", "space_number": 4, "outcome": null}}),
        ),
        workspace(
            json!({"kind": "gate_decided", "gate": {"item": 3, "number": "4.3",
            "space_number": 4, "subject": "push", "reason": "safe", "verdict": "allow",
            "agent": "claude", "rule": "pushes", "session": "s1"}}),
        ),
        workspace(
            json!({"kind": "gate_decided", "gate": {"item": 4, "number": "4.4",
            "space_number": 4, "subject": "merge", "reason": "unsafe", "verdict": "deny"}}),
        ),
        workspace(
            json!({"kind": "blocker_added", "blocker": {"kind": "ci_run", "name": "run",
            "reason": "CI is down", "target": "https://forge.example/team/repo/actions/runs/3",
            "cleared": "passed", "lookup_failed": "timed out", "step": "Fix"}}),
        ),
        workspace(
            json!({"kind": "blocker_removed", "blocker": {"kind": "pr", "name": "#12",
            "reason": "waits", "target": "https://forge.example/team/repo/pulls/12"}}),
        ),
        workspace(
            json!({"kind": "blocker_removed", "blocker": {"kind": "issue", "name": "#9",
            "reason": "waits", "target": "https://forge.example/team/repo/issues/9",
            "recorded": {"dependency": {"issue": "https://forge.example/team/repo/issues/3",
                "state": "written"}}}}),
        ),
        workspace(json!({"kind": "progress_changed", "progress": {
            "status": null, "current": null, "updated_at": 1795912803, "steps": [],
            "blockers": recorded_blockers()}})),
        // A blocker the forge refused, which migration 417 left without
        // where it was recorded.
        workspace(json!({"kind": "progress_changed", "progress": {
            "status": null, "current": null, "updated_at": 1795912802, "steps": [],
            "blockers": [{"kind": "issue", "name": "#3", "reason": "needs a fix",
                "target": "https://forge.example/team/repo/issues/9"}]}})),
    ];
    let bare = [
        "ready",
        "setup_failed",
        "completed",
        "undone",
        "removal_started",
        "removed",
        "retained",
        "branch_changed",
        "renamed",
        "restored",
    ];
    events.extend(bare.map(|kind| workspace(json!({"kind": kind}))));
    let causes = [
        "idle",
        "issue",
        "pr",
        "completion",
        "missing_directory",
        "disk_space",
        "merged",
        "removed",
        "parent",
        "repository",
        "parent_completion",
        "start_failed",
        "blocker",
        "absorbed",
    ];
    events.extend(causes.map(|cause| workspace(json!({"kind": "retained", "cause": cause}))));
    let link = |kind, relation, url| json!({"kind": kind, "relation": relation, "url": url});
    events.extend([
        workspace(json!({"kind": "linked", "link": link("issue", "assigned", "#3")})),
        workspace(json!({"kind": "linked", "link": link("pr", "opened", "#12")})),
        workspace(json!({"kind": "unlinked", "link": link("ci", "related", "run 3")})),
    ]);
    events.extend(
        ["working", "waiting", "idle"].map(|state| {
            workspace(json!({"kind": "agent_state", "agent_state": {"state": state}}))
        }),
    );
    let changes = [
        "open",
        "edit",
        "comment",
        "edit_comment",
        "close",
        "reopen",
        "merge",
        "auto_merge",
        "cancel_auto_merge",
        "update",
        "reply",
        "resolve",
        "unresolve",
        "review",
        "approve",
        "request_changes",
        "react",
        "unreact",
        "rerun",
        "cancel",
    ];
    events.extend(changes.map(|action| {
        workspace(
            json!({"kind": "item_changed", "item": {"action": action, "kind": "pr",
            "url": "https://forge.example/team/repo/pulls/12"}}),
        )
    }));
    let updates = [
        "comment",
        "ci_completed",
        "merge_conflict",
        "closed",
        "merged",
        "reopened",
        "edited",
        "lookup_failed",
        "base_merged",
    ];
    events.extend(updates.map(|update| {
        workspace(
            json!({"kind": "item_activity", "item_activity": {"kind": "issue",
            "url": "https://forge.example/team/repo/issues/3",
            "update": {"kind": update, "message": "it changed"}}}),
        )
    }));
    events.extend(["family", "repository"].map(|source| {
        workspace(
            json!({"kind": "command_ran", "command": {"command": {"named": "lint"},
            "duration_ms": 300, "peak": 1024, "whole": true,
            "estimate": {"memory": 2000, "source": source}}}),
        )
    }));
    events.extend(["server", "simulator"].map(|preset| {
        workspace(
            json!({"kind": "demo_started", "demo": {"name": "demo", "preset": preset,
            "udid": null}}),
        )
    }));
    let stops = [
        json!({"kind": "idle_sleep"}),
        json!({"kind": "making_room"}),
        json!({"kind": "blocked"}),
        json!({"kind": "turn_retry"}),
        json!({"kind": "protection", "reason": "memory"}),
        json!({"kind": "restart"}),
        json!({"kind": "signal", "signal": "SIGHUP", "reached": "wrapper"}),
        json!({"kind": "signal", "signal": "SIGTERM", "reached": "agent"}),
        json!({"kind": "signal", "signal": "SIGKILL", "reached": "agent"}),
        json!({"kind": "oom_kill"}),
        json!({"kind": "machine_down"}),
        json!({"kind": "shutdown"}),
        json!({"kind": "user_stop"}),
        json!({"kind": "removal"}),
        json!({"kind": "requested", "reason": "asked"}),
    ];
    events.extend(stops.map(|cause| {
        workspace(json!({"kind": "agent_stopped", "agent": {"name": "claude",
            "execution_id": "run-1", "exit_code": null, "mode": "worker", "cause": cause}}))
    }));
    let outcomes = [
        "done",
        "fixed",
        "false-positive",
        "wont-fix",
        "deferred",
        "duplicate",
        "withdrawn",
        "closed",
    ];
    events.extend(outcomes.map(|outcome| {
        workspace(
            json!({"kind": "thread_resolved", "thread": {"item": 1, "name": "Question",
            "number": "4.1", "space_number": 4, "outcome": outcome}}),
        )
    }));
    let statuses = ["pending", "approved", "denied", "outdated", "withdrawn"];
    events.extend(statuses.map(|status| {
        let kind = match status {
            "pending" => "approval_requested",
            _ => "approval_decided",
        };
        workspace(
            json!({"kind": kind, "approval": {"item": 5, "number": "4.5",
            "space_number": 4, "status": status, "subject": "push", "target": "fix"}}),
        )
    }));
    events.extend(["escalate", "failed"].map(|verdict| {
        workspace(
            json!({"kind": "gate_decided", "gate": {"item": 6, "number": "4.6",
            "space_number": 4, "subject": "merge", "reason": "unsure", "verdict": verdict}}),
        )
    }));
    events.extend(["space", "launch", "setup", "placement"].map(|kind| {
        workspace(
            json!({"kind": "blocker_cleared", "blocker": {"kind": kind, "name": "it",
            "reason": "waits", "target": "it"}}),
        )
    }));
    events.extend(["merge", "rebase"].map(|method| {
        workspace(json!({"kind": "absorbed", "absorb": {"space": chat_child,
            "method": method}}))
    }));
    events
}

fn file_events() -> Vec<Value> {
    let file = json!({
        "id": 1, "space": {"id": "work", "kind": "workspace", "name": "fix"},
        "source": "handoff", "name": "session.jsonl", "title": "The session",
        "path": "/state/files/1", "bytes": 120, "created_at": 1795912801,
        "expires_at": 1796912801,
        "attached_by": {"kind": "agent", "agent": "claude", "execution": "run-1",
            "session": "s1"},
        "session": {"agent": "claude", "file": "s1.jsonl", "integration": "claude",
            "session": "s1", "transcript": true},
    });
    let mut events = vec![
        json!({"kind": "file_added", "space_id": "work", "repository_id": "repo",
            "file": file}),
        json!({"kind": "file_removed", "space_id": "chat", "repository_id": null, "file": {
            "id": 2, "space": {"id": "chat", "kind": "chat", "name": "talk"},
            "source": "message", "name": "notes.md", "machine": "laptop", "bytes": 3,
            "created_at": 1795912801, "attached_by": {"kind": "user"}}}),
        json!({"kind": "file_added", "space_id": "work", "repository_id": "repo", "file": {
            "id": 3, "space": {"id": "work", "kind": "workspace", "name": "fix"},
            "source": "result", "name": "out.txt", "path": "/state/files/3", "bytes": 3,
            "created_at": 1795912801, "expires_at": null, "title": null, "session": null,
            "attached_by": {"kind": "agent", "agent": "codex", "execution": "run-2"}}}),
    ];
    events.extend(["added", "alert", "thread"].map(|source| {
        json!({"kind": "file_added", "space_id": "work", "repository_id": "repo", "file": {
            "id": 4, "space": {"id": "work", "kind": "workspace", "name": "fix"},
            "source": source, "name": "it.txt", "path": "/state/files/4", "bytes": 1,
            "created_at": 1795912801, "attached_by": {"kind": "user"},
            "session": {"agent": "pi", "file": "pi.jsonl", "integration": "none",
                "session": "p1"}}})
    }));
    events
}

fn shoal_events() -> Vec<Value> {
    vec![
        json!({"kind": "daemon_started", "version": "0.22.0"}),
        json!({"kind": "daemon_stopped", "error": "killed"}),
        json!({"kind": "daemon_restarted"}),
        json!({"kind": "config_reloaded", "error": "invalid"}),
        json!({"kind": "cleanup_ran", "removed": ["fix", "talk"]}),
    ]
}

/// A blocker for each place an issue or PR blocker is recorded.
fn recorded_blockers() -> Value {
    let issue = "https://forge.example/team/repo/issues/3";
    let dependencies = ["writing", "written", "existing"]
        .map(|state| json!({"dependency": {"issue": issue, "state": state}}));
    let sections =
        ["listing", "listed"].map(|state| json!({"section": {"issue": issue, "state": state}}));
    let shoal_only =
        ["setting", "unassigned"].map(|reason| json!({"shoal_only": {"reason": reason}}));
    let recorded = dependencies.into_iter().chain(sections).chain(shoal_only);
    let blockers: Vec<Value> = recorded
        .map(|recorded| {
            json!({"kind": "issue", "name": "#3", "reason": "needs a fix",
                "target": "https://forge.example/team/repo/issues/9", "recorded": recorded})
        })
        .collect();
    Value::from(blockers)
}
