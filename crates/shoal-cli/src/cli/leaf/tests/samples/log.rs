//! Log entries: each kind of space event with each value its details
//! take, attached files and Shoal's own events.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_protocol::log::LogEntry;

use super::{COMMIT, OTHER_SPACE, REPOSITORY, SPACE, with, without};
use crate::cli::leaf::tests::decoded;

const EXECUTION: &str = "2dc8e6d1-4a62-4538-aa75-8c773ce7ba22";
const ISSUE: &str = "https://git.example.com/owner/repo/issues/12";
const PR: &str = "https://git.example.com/owner/repo/pulls/14";
const RUN: &str = "https://git.example.com/owner/repo/actions/runs/2765";

pub(in crate::cli::leaf::tests) fn entries() -> Result<Vec<LogEntry>> {
    decoded(values())
}

/// The entries as the JSON a log prints, which `shoal internal events`
/// streams too.
pub(in crate::cli::leaf::tests) fn values() -> Vec<Value> {
    let mut log = Log::default();
    lifecycle(&mut log);
    turns(&mut log);
    items(&mut log);
    demos(&mut log);
    agents(&mut log);
    conversation(&mut log);
    progress(&mut log);
    work(&mut log);
    files(&mut log);
    shoal(&mut log);
    log.entries
}

#[derive(Default)]
struct Log {
    entries: Vec<Value>,
}

impl Log {
    /// An entry of `kind`, numbered after the ones before it.
    fn entry(&mut self, kind: &str, fields: Value) {
        let id = 101 + self.entries.len();
        let entry = json!({"type": kind, "id": id, "created_at": 1795900000 + id});
        self.entries.push(with(entry, fields));
    }

    /// An event of a workspace, with `details`.
    fn event(&mut self, details: Value) {
        self.event_as(json!({}), details);
    }

    /// An event of a workspace, `space` in place of its defaults, such as
    /// the event's cause.
    fn event_as(&mut self, space: Value, details: Value) {
        let base = json!({
            "space_id": SPACE,
            "space_kind": "workspace",
            "path": "/src/shoal/fix-login",
            "branch": "fix-login",
            "repository_id": REPOSITORY,
            "name": "Fix login",
            "cause": null,
            "error": null,
        });
        self.entry("event", with(with(base, space), details));
    }

    fn caused(&mut self, cause: &str, details: Value) {
        self.event_as(json!({"cause": cause}), details);
    }
}

fn workspace_ref() -> Value {
    json!({"branch": "main", "id": OTHER_SPACE, "name": "Base"})
}

fn child_workspace() -> Value {
    json!({"id": OTHER_SPACE, "name": "Child", "kind": "workspace", "branch": "child"})
}

fn child_chat() -> Value {
    json!({"id": OTHER_SPACE, "name": "Plan", "kind": "chat"})
}

/// A space's lifecycle and links, with one cause each.
fn lifecycle(log: &mut Log) {
    log.caused(
        "manual",
        json!({
            "kind": "created",
            "base_ref": "refs/heads/main",
            "base_workspace": workspace_ref(),
            "parent": child_workspace(),
        }),
    );
    log.entry(
        "event",
        json!({
            "space_id": SPACE,
            "space_kind": "chat",
            "repository_id": null,
            "name": "Plan",
            "cause": "idle",
            "error": null,
            "kind": "created",
            "base_ref": null,
            "base_workspace": null,
            "parent": child_chat(),
        }),
    );
    log.caused("issue", json!({"kind": "ready"}));
    log.event_as(
        json!({"cause": "pr", "error": "setup exited with status 1"}),
        json!({"kind": "setup_failed"}),
    );
    log.caused("completion", json!({"kind": "completed"}));
    log.caused("missing_directory", json!({"kind": "undone"}));
    log.caused("disk_space", json!({"kind": "removal_started"}));
    log.caused("merged", json!({"kind": "removed"}));
    log.caused("removed", json!({"kind": "retained"}));
    log.event_as(
        json!({"cause": "parent", "branch": null}),
        json!({"kind": "branch_changed"}),
    );
    log.caused(
        "repository",
        json!({"kind": "review_ready", "review": {"kind": "pr", "url": PR}}),
    );
    log.event(json!({"kind": "review_cleared", "review": {"kind": "issue", "url": null}}));
    log.caused(
        "parent_completion",
        json!({
            "kind": "base_changed",
            "base_workspace": with(workspace_ref(), json!({"branch": null})),
        }),
    );
    log.caused(
        "start_failed",
        json!({"kind": "parent_changed", "parent": without(child_workspace(), &["branch"])}),
    );
    log.caused(
        "blocker",
        json!({"kind": "linked", "link": {"kind": "issue", "relation": "assigned", "url": ISSUE}}),
    );
    log.caused(
        "absorbed",
        json!({"kind": "unlinked", "link": {"kind": "pr", "relation": "opened", "url": PR}}),
    );
    log.event(json!({"kind": "linked", "link": {"kind": "ci", "relation": "related", "url": RUN}}));
    log.event(json!({"kind": "renamed"}));
    log.event(json!({"kind": "restored"}));
}

fn turns(log: &mut Log) {
    for state in [
        json!("working"),
        json!("waiting"),
        json!("idle"),
        Value::Null,
    ] {
        log.event(json!({"kind": "agent_state", "agent_state": {"state": state}}));
    }
}

/// Each change Shoal made to an issue, PR or run, and each kind of
/// activity on one.
fn items(log: &mut Log) {
    let kinds = ["issue", "pr", "ci"];
    let actions = [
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
    for (action, kind) in actions.into_iter().zip(kinds.iter().cycle()) {
        log.event(json!({
            "kind": "item_changed",
            "item": {"action": action, "kind": kind, "url": PR},
        }));
    }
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
    for (update, kind) in updates.into_iter().zip(kinds.iter().cycle()) {
        log.event(json!({"kind": "item_activity", "item_activity": {
            "kind": kind,
            "url": PR,
            "update": {"kind": update, "message": "Merged"},
        }}));
    }
}

/// Demos of each preset, and simulators.
fn demos(log: &mut Log) {
    for (kind, name, preset, udid) in [
        ("demo_started", "web", json!("server"), Value::Null),
        ("demo_stopped", "site", json!("web"), Value::Null),
        ("demo_started", "app", json!("simulator"), json!("A1B2")),
        ("demo_started", "tui", Value::Null, Value::Null),
    ] {
        log.event(json!({"kind": kind, "demo": {"name": name, "preset": preset, "udid": udid}}));
    }
    let simulator = json!({
        "device": "iPhone 16",
        "name": "shoal-1",
        "runtime": "iOS 18.2",
        "udid": "A1B2",
    });
    log.event(json!({"kind": "simulator_acquired", "simulator": simulator.clone()}));
    let released = with(simulator, json!({"udid": null}));
    log.event(json!({"kind": "simulator_released", "simulator": released}));
}

/// Agents' starts, stops and exits, with every cause of a stop.
fn agents(log: &mut Log) {
    let agent = json!({
        "name": "claude",
        "execution_id": EXECUTION,
        "mode": "worker",
        "exit_code": null,
    });
    for source in [
        json!({"kind": "manual"}),
        json!({"kind": "trigger", "name": "nightly"}),
    ] {
        let agent = with(agent.clone(), json!({"source": source}));
        log.event(json!({"kind": "agent_started", "agent": agent}));
    }
    for cause in [
        json!({"kind": "idle_sleep"}),
        json!({"kind": "making_room"}),
        json!({"kind": "blocked"}),
        json!({"kind": "turn_retry"}),
        json!({"kind": "protection", "reason": "low memory"}),
        json!({"kind": "restart"}),
        json!({"kind": "signal", "signal": "SIGHUP", "reached": "wrapper"}),
        json!({"kind": "signal", "signal": "SIGTERM", "reached": "agent"}),
        json!({"kind": "signal", "signal": "SIGKILL", "reached": "agent"}),
        json!({"kind": "oom_kill"}),
        json!({"kind": "machine_down"}),
        json!({"kind": "shutdown"}),
        json!({"kind": "user_stop"}),
        json!({"kind": "removal"}),
        json!({"kind": "requested", "reason": "its turn ended"}),
    ] {
        let agent = with(agent.clone(), json!({"cause": cause}));
        log.event(json!({"kind": "agent_stopped", "agent": agent}));
    }
    log.event(json!({"kind": "agent_exited", "agent": {
        "name": "codex",
        "execution_id": null,
        "mode": null,
        "exit_code": 137,
        "oom_kills": 1,
        "cause": null,
        "source": null,
    }}));
    log.event_as(
        json!({"error": "continue with the installed shoal: Permission denied (os error 13)"}),
        json!({"kind": "restore_failed", "agent": {
            "name": "claude",
            "execution_id": "e1",
            "mode": "worker",
            "exit_code": 1,
        }}),
    );
}

/// Threads, approvals, the gate's verdicts and alerts.
fn conversation(log: &mut Log) {
    let thread = json!({
        "space_number": 3,
        "item": 2,
        "number": "3.2",
        "name": "Retries are unbounded",
    });
    let opened = with(
        thread.clone(),
        json!({"sender": "3", "text": "Cap them.", "to": "the user"}),
    );
    log.event(json!({"kind": "thread_opened", "thread": opened}));
    log.event(json!({"kind": "thread_posted", "thread": thread}));
    let forwarded = with(thread.clone(), json!({"outcome": null}));
    log.event(json!({"kind": "thread_forwarded", "thread": forwarded}));
    for outcome in [
        "answered",
        "done",
        "fixed",
        "false-positive",
        "wont-fix",
        "deferred",
        "duplicate",
        "withdrawn",
        "closed",
    ] {
        let resolved = with(thread.clone(), json!({"outcome": outcome}));
        log.event(json!({"kind": "thread_resolved", "thread": resolved}));
    }
    let approval = json!({
        "space_number": 3,
        "item": 4,
        "number": "3.4",
        "subject": "port web",
        "target": "port/web",
    });
    let requested = with(approval.clone(), json!({"status": "pending"}));
    log.event(json!({"kind": "approval_requested", "approval": requested}));
    for status in ["approved", "denied", "outdated", "withdrawn"] {
        let decided = with(approval.clone(), json!({"status": status}));
        log.event(json!({"kind": "approval_decided", "approval": decided}));
    }
    let gate = json!({
        "item": 5,
        "number": "3.5",
        "space_number": 3,
        "subject": "push",
        "reason": "safe",
    });
    let allowed = with(
        gate.clone(),
        json!({"verdict": "allow", "agent": "claude", "rule": "push", "session": "s-1"}),
    );
    log.event(json!({"kind": "gate_decided", "gate": allowed}));
    for verdict in ["deny", "escalate", "failed"] {
        let decided = with(gate.clone(), json!({"verdict": verdict}));
        log.event(json!({"kind": "gate_decided", "gate": decided}));
    }
    log.event(json!({"kind": "alert_sent", "alert": {"alerts": [7, 8], "message": "CI failed"}}));
    log.event(json!({"kind": "alert_sent", "alert": {"message": "Ready for review"}}));
}

/// Progress, blockers of every kind, and children.
fn progress(log: &mut Log) {
    let blocker = json!({"name": "#1468", "reason": "CI runner is down", "target": ISSUE});
    let blocked = |fields: Value| with(blocker.clone(), fields);
    let mut blockers = vec![
        blocked(json!({"kind": "pr", "lookup_failed": "not found"})),
        blocked(json!({"kind": "ci_run"})),
    ];
    let dependencies = ["writing", "written", "existing"]
        .map(|state| json!({"dependency": {"issue": ISSUE, "state": state}}));
    let sections =
        ["listing", "listed"].map(|state| json!({"section": {"issue": ISSUE, "state": state}}));
    let shoal_only =
        ["setting", "unassigned"].map(|reason| json!({"shoal_only": {"reason": reason}}));
    for recorded in dependencies.into_iter().chain(sections).chain(shoal_only) {
        blockers.push(blocked(json!({"kind": "issue", "recorded": recorded})));
    }
    log.event(json!({"kind": "progress_changed", "progress": {
        "blockers": blockers,
        "current": 1,
        "status": "Fixing the query",
        "steps": [
            {"done": true, "name": "Reproduce"},
            {"blockers": [
                blocked(json!({"kind": "setup"})),
                blocked(json!({"kind": "placement"})),
            ], "done": false, "name": "Fix"},
        ],
        "updated_at": 1795900100,
    }}));
    log.event(json!({"kind": "progress_changed", "progress": {
        "current": null,
        "status": null,
        "steps": [],
        "updated_at": 1795900200,
    }}));
    log.event(json!({
        "kind": "blocker_added",
        "blocker": blocked(json!({"kind": "space", "step": "2"})),
    }));
    log.event(json!({"kind": "blocker_removed", "blocker": blocked(json!({"kind": "launch"}))}));
    log.event(json!({
        "kind": "blocker_cleared",
        "blocker": blocked(json!({
            "kind": "issue",
            "cleared": "closed",
            "lookup_failed": "timed out",
            "recorded": {"dependency": {"issue": ISSUE, "state": "written"}},
        })),
    }));
    log.event(json!({"kind": "child_created", "child": child_workspace()}));
    log.event(json!({"kind": "child_removed", "child": child_chat()}));
}

/// Absorbs, conversions, jobs, commands and merges.
fn work(log: &mut Log) {
    log.event(json!({"kind": "absorbed", "absorb": {
        "carried": ["notes.md"],
        "children": [child_chat()],
        "files": ["report.md"],
        "links": [ISSUE],
        "method": "squash",
        "space": child_workspace(),
        "threads": [{"space_number": 4, "item": 1, "number": "4.1"}],
    }}));
    log.event(json!({
        "kind": "absorbed_space",
        "absorb": {"space": child_workspace(), "method": "merge"},
    }));
    for method in [json!("rebase"), Value::Null] {
        log.event(json!({
            "kind": "absorbed",
            "absorb": {"space": child_workspace(), "method": method},
        }));
    }
    log.event(json!({"kind": "converted", "handoff": {
        "from": {"agent": "claude", "integration": "claude", "session": "s-1"},
        "to": {"agent": "codex", "integration": "codex"},
    }}));
    log.event(json!({"kind": "converted", "handoff": {
        "from": {"agent": "aider", "integration": "none"},
        "to": {"agent": "claude", "integration": "claude"},
    }}));
    log.event(json!({"kind": "converted", "handoff": null}));
    log.event(json!({"kind": "job_ended", "job": {
        "name": "test",
        "omitted": 2,
        "reason": "failed",
        "run": RUN,
        "stopped": [{"command": "cargo test", "pid": 4242}],
    }}));
    log.event(json!({"kind": "job_ended", "job": {
        "name": "lint",
        "reason": "cancelled",
        "run": RUN,
        "stopped": [],
    }}));
    log.event(json!({"kind": "command_ran", "command": {
        "command": {"named": "test"},
        "duration_ms": 61000,
        "oom_killed": true,
        "peak": 2147483648_u64,
        "whole": true,
    }}));
    log.event(json!({"kind": "command_ran", "command": {
        "command": {"argv": ["cargo", "build"]},
        "duration_ms": 5000,
        "peak": 1073741824,
        "whole": false,
    }}));
    for source in ["own", "family", "repository"] {
        log.event(json!({"kind": "command_ran", "command": {
            "command": {"named": "build"},
            "duration_ms": 30000,
            "peak": 1610612736,
            "whole": true,
            "estimate": {"memory": 1073741824, "source": source},
        }}));
    }
    log.event(json!({"kind": "no_merge_runs", "merge": {"commit": COMMIT, "pr": PR}}));
    log.event(json!({"kind": "no_merge_runs", "merge": {"commit": COMMIT}}));
    log.event(
        json!({"kind": "ci_cancelled", "cancel": {"commit": COMMIT, "pr": PR,
        "runs": ["https://forge.example/team/repo/actions/runs/3"]}}),
    );
}

/// Files added and removed, from each source and attacher, kept here or on
/// another machine.
fn files(log: &mut Log) {
    let attached = json!({
        "id": 9,
        "space": {"id": SPACE, "kind": "workspace", "name": "Fix login"},
        "name": "report.md",
        "bytes": 2048,
        "created_at": 1795900000,
    });
    let user = json!({"kind": "user"});
    let files = [
        json!({
            "source": "message",
            "attached_by": user,
            "path": "/files/report.md",
            "expires_at": 1796500000,
            "title": "Report",
            "session": {
                "agent": "claude",
                "file": "s-1.jsonl",
                "integration": "claude",
                "session": "s-1",
                "transcript": true,
            },
        }),
        json!({
            "source": "added",
            "attached_by": {
                "kind": "agent",
                "agent": "claude",
                "execution": EXECUTION,
                "session": "s-1",
            },
            "machine": "laptop",
            "expires_at": null,
            "title": null,
            "session": {
                "agent": "codex",
                "file": "s-2.jsonl",
                "integration": "codex",
                "session": "s-2",
            },
        }),
        json!({
            "source": "result",
            "attached_by": {"kind": "agent", "agent": "codex", "execution": EXECUTION},
            "path": "/files/a.txt",
            "space": {"id": SPACE, "kind": "chat", "name": "Plan"},
        }),
        json!({
            "source": "alert",
            "attached_by": user,
            "path": "/files/b.txt",
            "session": {"agent": "aider", "file": "s-3", "integration": "none", "session": "s-3"},
        }),
        json!({"source": "thread", "attached_by": user, "path": "/files/c.txt"}),
        json!({"source": "handoff", "attached_by": user, "path": "/files/d.txt"}),
    ];
    let kinds = ["file_added", "file_removed"];
    for (index, (file, kind)) in files.into_iter().zip(kinds.iter().cycle()).enumerate() {
        log.entry(
            "file",
            json!({
                "kind": kind,
                "space_id": SPACE,
                "repository_id": (index > 0).then_some(REPOSITORY),
                "file": with(attached.clone(), file),
            }),
        );
    }
}

/// The daemon's own events.
fn shoal(log: &mut Log) {
    log.entry(
        "shoal",
        json!({"kind": "daemon_started", "version": "0.42.0"}),
    );
    log.entry("shoal", json!({"kind": "daemon_stopped"}));
    log.entry(
        "shoal",
        json!({"kind": "daemon_restarted", "version": null}),
    );
    log.entry(
        "shoal",
        json!({"kind": "config_reloaded", "error": "invalid TOML"}),
    );
    log.entry(
        "shoal",
        json!({"kind": "cleanup_ran", "removed": ["Fix login"], "error": null}),
    );
}
