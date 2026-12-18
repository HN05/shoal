use serde_json::{Value, json};

use super::*;

/// A worktree's removal checkpoint, as its record keeps it.
fn checkpoint(number: u64, cause: &str, expires_at: i64) -> Value {
    json!({"worktree_id": "work", "repository_id": "repo", "number": number,
        "expires_at": expires_at, "cause": cause, "branch": "topic", "head": "a".repeat(40),
        "commit": "b".repeat(40), "files_omitted": false, "created_at": 10})
}

fn links() -> Value {
    json!({"issues": [], "prs": [], "opened": [], "related": []})
}

fn progress() -> Value {
    let blockers = ["space", "issue", "pr", "ci_run", "launch", "setup"].map(|kind| {
        let mut blocker =
            json!({"kind":kind, "target":"dependency", "name":"base", "reason":"Wait for work"});
        let step = match kind {
            "issue" => {
                blocker["lookup_failed"] = json!("503");
                json!({"key": "fix"})
            }
            "pr" => json!({"name": "Test"}),
            _ => Value::Null,
        };
        json!({"blocker": blocker, "step": step})
    });
    json!({"status":"Waiting", "steps":[
        {"name":"Read","state":"done"},
        {"name":"Fix","state":"active","key":"fix"},
        {"name":"Test","state":"pending"}
    ], "updated_at":23, "blockers": blockers})
}

/// A narrowing that sets every permission.
fn every_permission() -> Value {
    json!({
        "issue_open": "propose", "pr_open": "gate", "issue_other_repositories": "deny",
        "merge": "direct", "push": "deny", "api_writes": "deny", "daemon": "propose",
        "admin": "direct", "skip_queue": "deny", "user_holds": "propose", "notifications": "deny",
        "decide": "direct", "ci_approve": "direct", "pr_review": "propose", "triggers": "deny", "skills": "propose", "labels": "direct",
        "read_any_space": "deny", "control_any_space": "propose", "agent_tool_calls": "gate",
        "read_store": "propose",
    })
}

/// Stopped agents, which take every part of their record.
fn agents() -> Value {
    json!([{
        "execution": "run-1",
        "record": {
            "agent": "claude", "cause": {"kind": "user_stop"}, "stage": "stopped",
            "origin": {"host": "rex", "place": "block:1", "group": "session:01a1",
                "data": {"bin_dir": "/usr/bin"}, "owned": true, "instance": "2",
                "nested": {"host": "zmx", "place": "chat-1", "nested": {"host": "herdr"}}},
            "waiting": {"pid": 123, "birth": "Sat Nov 28 10:00:00 2026"},
            "session": "s1", "moved": true,
            "copied": {"earlier_files": true, "held_elsewhere": true},
            "converted": true, "handoff": {"told": "Carry on", "note": "Read the notes"},
            "turn": "working", "model": "opus", "effort": "high", "mode": "worker",
            "narrowing": every_permission(), "for_load": true,
        },
        "stopped_at": 20,
    }, {
        "execution": "run-2",
        "record": {"agent": "codex", "stage": "stopping", "copied": {}, "mode": "worker",
            "origin": {"host": "terminal"},
            "waiting": {"pid": 456, "birth": "Sat Nov 28 10:00:01 2026",
                "unique": {"boot": "b1", "id": 9}}},
        "stopped_at": 21,
    }, {
        "execution": "run-3",
        "record": {"agent": "codex", "mode": "worker"},
        "stopped_at": 22,
    }])
}

/// Last sessions, which take every part of theirs.
fn last_sessions() -> Value {
    json!([{
        "execution": "run-4", "agent": "claude", "session": "s3", "moved": true,
        "copied": {}, "converted": true, "handoff": {"told": "Carry on"},
        "origin": {"host": "tmux", "place": "%1"},
        "stop": {"cause": {"kind": "idle_sleep"}, "at": 30}, "turn": "idle", "model": "sonnet",
        "mode": "worker", "narrowing": {"issue_open": "gate", "pr_open": "propose",
            "issue_other_repositories": "propose", "push": "gate", "notifications": "direct",
            "merge": "deny", "agent_tool_calls": "propose"},
    }, {
        "execution": "run-5", "agent": "codex", "stop": {}, "turn": "waiting",
        "effort": "low", "mode": "plan",
        "narrowing": {"issue_other_repositories": "gate", "push": "direct",
            "api_writes": "propose", "pr_open": "direct", "agent_tool_calls": "direct"},
    }, {
        "execution": "run-6", "agent": "codex", "mode": "worker",
        "origin": {"host": "zellij"},
    }])
}

/// A stopped agent for each cause.
fn stopped_for_each_cause() -> Value {
    let causes = shoal_protocol::test_support::end_causes::samples().into_iter();
    let agents = causes.enumerate().map(|(number, cause)| {
        json!({"execution": format!("cause-{number}"), "stopped_at": 1,
            "record": {"agent": "claude", "mode": "worker", "cause": cause}})
    });
    Value::Array(agents.collect())
}

/// A last session for each cause.
fn ended_for_each_cause() -> Value {
    let causes = shoal_protocol::test_support::end_causes::samples().into_iter();
    let sessions = causes.enumerate().map(|(number, cause)| {
        json!({"execution": format!("ended-{number}"), "agent": "claude", "mode": "worker",
            "stop": {"cause": cause}})
    });
    Value::Array(sessions.collect())
}

/// Removal records as their rows keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredRemoval> {
    let mut samples = vec![
        json!({
            "parent": {"id": "parent", "name": "parent", "worktree": {"branch": "main"}},
            "links": {
                "issues": [{"kind": "issue", "url": "https://forge.example/team/repo/issues/3",
                    "title": "Fix it"}],
                "prs": [{"kind": "pr", "url": "https://forge.example/team/repo/pulls/4"}],
                "opened": [{"kind": "issue", "url": "https://forge.example/team/repo/issues/5",
                    "title": "Found"}],
                "related": [{"kind": "ci",
                    "url": "https://forge.example/team/repo/actions/runs/6"},
                    {"kind": "issue", "url": "https://forge.example/team/repo/issues/12"}],
                "subject": "https://forge.example/team/repo/issues/12",
                "assignees": [
                    {"url": "https://forge.example/team/repo/issues/3", "account": "agent",
                        "added": false},
                    {"url": "https://forge.example/team/repo/issues/3", "account": "user",
                        "added": true},
                ],
            },
            "agents": agents(), "last_sessions": last_sessions(),
            "session_files": [{"agent": "claude", "session": "s3", "path": "s3.jsonl",
                "size": 40}],
            "cause": "manual", "removed_at": 40,
            "worktree": {
                "checkpoint": checkpoint(1, "removal", 200),
                "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
                "branch": "topic", "setup_skipped": true,
            },
        }),
        json!({
            "parent": {"id": "chat", "name": "talk"},
            "links": links(), "cause": "idle", "removed_at": 41,
            "progress": progress(),
            "launch": {"launch": {"agent": "claude", "prompt": "Fix the login",
                "mode": "worker", "model": {"model": "opus"}},
                "assignment_blockers": [["https://forge.example/team/repo/issues/3"]],
                "blockers": ["https://forge.example/team/repo/issues/3", {"space":"dependency"}], "priority": 75},
            "worktree": {
                "checkpoint": {"worktree_id": "work", "repository_id": "repo", "number": 2,
                    "expires_at": 201, "name": "before", "cause": "manual", "branch": null,
                    "head": "a".repeat(40), "commit": "a".repeat(40), "files_omitted": true,
                    "created_at": 11},
                "base": {"commit": "c".repeat(40)},
                "at": {"commit": "d".repeat(40), "made_for": {"pr": 7}},
            },
        }),
        json!({
            "links": links(), "cause": "merged", "removed_at": 42,
            "progress": {"status":null, "steps":[], "blockers":[], "updated_at":24,
                "ignored_dependencies": ["https://forge.example/team/repo/issues/2"],
                "issue_waits": {"https://forge.example/team/repo/issues/4": [
                    ["issue", "https://forge.example/team/repo/issues/3"]
                ]}},
            "worktree": {
                "checkpoint": checkpoint(3, "agent_stopped", 202),
                "at": {"commit": "d".repeat(40), "made_for": {"ref": "v1.0"}},
            },
        }),
        json!({
            "parent": {"id": "parent", "name": "parent", "worktree": {}},
            "links": links(), "cause": "parent", "removed_at": 43,
            "launch": {"launch": {"agent": "codex", "prompt": null, "narrowing": {"merge": "propose"}, "model": {"effort": "low"}, "args": ["--fast"], "fork": "parent-session", "issue": {"url": "https://forge.example/team/repo/issues/3", "title": "Fix it", "labels": ["bug"]}, "run": "https://forge.example/team/repo/actions/runs/6", "env": {"TERM": "xterm"}, "now": true, "here": true, "replace": true, "source": {"kind": "manual"}}, "pr": "https://forge.example/team/repo/pulls/4"},
            "worktree": {"checkpoint": checkpoint(4, "restore", 203),
                "at": {"commit": "d".repeat(40)}},
        }),
        json!({
            "links": links(), "cause": "repository", "removed_at": 44,
            "launch": {"launch": {"agent": "claude", "prompt": null, "issue": {"url": "https://forge.example/team/repo/issues/3", "title": "Fix it"}, "source": {"kind": "trigger", "name": "nightly", "firing": "nightly"}}, "pr": "4",
                "failed": "the place did not open"},
            "worktree": {"checkpoint": checkpoint(5, "start", 204), "branch": "copy"},
        }),
        json!({
            "links": links(), "cause": "completion", "removed_at": 45,
            "worktree": {"checkpoint": checkpoint(6, "refresh", 205), "branch": "copy"},
            "disposable": true,
            "agent_started": true,
        }),
        json!({
            "links": links(), "cause": "start_failed", "removed_at": 46,
            "mode": "chat", "narrowing": {"merge": "propose", "skip_queue": "propose",
                "decide": "deny", "issue_open": "direct", "issue_other_repositories": "direct",
                "api_writes": "direct", "notifications": "deny", "push": "propose"},
        }),
        json!({
            "links": links(), "cause": "absorbed", "removed_at": 47,
            "mode": "chat", "narrowing": {"merge": "direct"}, "priority": 75,
        }),
        json!({
            "links": links(), "cause": "blocker", "removed_at": 48,
            "mode": "orchestrate", "root_dir": "/home/user/shoal",
        }),
    ];
    let causes = [
        "disk_space",
        "requested",
        "issue",
        "missing_directory",
        "parent_completion",
        "pr",
        "removed",
    ];
    samples.extend(
        causes.into_iter().map(
            |cause| json!({"links": links(), "cause": cause, "removed_at": 49, "mode": "chat"}),
        ),
    );
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 50,
        "worktree": {"checkpoint": checkpoint(7, "removal", 215), "branch": "fix-7",
            "builds_on": 7},
    }));
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 51, "mode": "chat",
        "agents": stopped_for_each_cause(), "last_sessions": ended_for_each_cause(),
    }));
    // A space with a worktree keeps its mode and permissions too.
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 52, "mode": "worker",
        "narrowing": {"push": "propose", "agent_tool_calls": "deny"},
        "worktree": {"checkpoint": checkpoint(8, "removal", 217), "branch": "topic"},
    }));
    // A worker whose worktree stayed for the spaces that hold it.
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 53, "mode": "worker",
        "worked_in": "kept-worktree",
    }));
    // A holder that took a worktree whose worker was gone.
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 54, "mode": "chat",
        "held_worktrees": [
            {"checkpoint": checkpoint(9, "removal", 218), "branch": "held",
                "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
                "builds_on": 7, "setup_skipped": true, "access": "write"},
            {"checkpoint": checkpoint(10, "removal", 219), "at": {"commit": "d".repeat(40)},
                "access": "read"},
        ],
    }));
    // A package of a workspace that goes on elsewhere, with the `shoal run`
    // commands that wait or run there.
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 55, "mode": "worker",
        "worktree": {"checkpoint": checkpoint(11, "removal", 220), "branch": "topic"},
        "runs": [
            {"command": ["cargo", "test"], "key": {"argv": ["cargo", "test"]},
                "working_directory": "crates/a", "env": {"RUST_LOG": "debug"},
                "arrived_at": 30},
            {"command": ["cargo", "nextest", "run", "--nocapture"], "key": {"named": "test"},
                "configured": {"definition": ["cargo", "nextest", "run"],
                    "forwarded_arguments": true},
                "now": true, "directory": "crates/a", "working_directory": "", "arrived_at": 31},
            {"command": ["cargo", "nextest", "run"], "key": {"named": "test"},
                "configured": {"definition": ["cargo", "nextest", "run"]},
                "working_directory": "", "arrived_at": 32},
        ],
    }));
    // Packages of workspaces still preparing, which carry the inputs of their
    // preparation in place of their worktrees.
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 56, "mode": "worker",
        "preparing": {"worktree_id": "work-12", "branch": "topic", "from": "new",
            "base": "main", "setup_skipped": true},
    }));
    samples.push(json!({
        "links": links(), "cause": "manual", "removed_at": 57, "mode": "worker",
        "preparing": {"worktree_id": "work-13", "branch": "fix-13", "from": "remote"},
    }));
    // Each sample is the space of the migration sample's row at its place.
    for (number, sample) in samples.iter_mut().enumerate() {
        if sample.get("parent").is_none() {
            sample["parent"] = json!(SpaceRef::root());
        }
        sample["name"] = json!(format!("space-{number}"));
    }
    serde_json::from_value(Value::Array(samples)).unwrap()
}

/// The removal records of the samples' spaces, each under an ID of its own.
pub(super) fn rows() -> Vec<RemovalRow> {
    (samples().into_iter().enumerate())
        .map(|(number, record)| RemovalRow {
            space_id: SpaceId::from(format!("space-{number}")),
            record,
        })
        .collect()
}
