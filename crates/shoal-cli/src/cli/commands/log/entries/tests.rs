use super::*;

fn event(record: serde_json::Value) -> LogEntry {
    let mut base = serde_json::json!({
        "type": "event",
        "id": 1,
        "created_at": 1,
        "space_id": "w",
        "repository_id": "r",
        "name": "fix",
        "cause": null,
        "error": null,
        "worktree": {"path": "/fix", "branch": "fix"},
    });
    let fields = base.as_object_mut().unwrap();
    fields.extend(record.as_object().unwrap().clone());
    if fields
        .get("worktree")
        .is_some_and(serde_json::Value::is_null)
    {
        fields.remove("worktree");
    }
    serde_json::from_value(base).unwrap()
}

fn details(record: serde_json::Value) -> String {
    describe(&event(record)).1
}

#[test]
fn a_failed_wake_names_the_failure() {
    let entry = event(serde_json::json!({"kind": "wake_failed", "error": "cannot submit prompt"}));
    assert_eq!(
        describe(&entry),
        ("Wake failed".into(), "cannot submit prompt".into())
    );
}

#[test]
fn details_name_what_each_entry_is_about() {
    assert_eq!(
        details(serde_json::json!({"kind": "outputs_reset", "bytes": 123})),
        "estimated savings of 123 bytes"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "created", "base_ref": "refs/heads/main",
            "parent": {"id": "p", "name": "plan-auth", "worktree": {}}})
        ),
        "from main, parent plan-auth"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "created", "base_ref": "refs/heads/main",
            "base_workspace": {"id": "b", "name": "api", "branch": "api-part"}})
        ),
        "from api-part"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "renamed", "name": "Login retries",
            "branch": "fix/login"})
        ),
        "Login retries"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "agent_started",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": null,
            "source": {"kind": "trigger", "name": "nightly", "firing": "nightly"}}})),
        "claude, trigger nightly"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "agent_exited",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": 2}})),
        "claude, exit code 2"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "agent_exited",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": 137, "oom_kills": 2}})),
        "claude, exit code 137, 2 killed for memory"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "restore_failed",
            "error": "continue with the installed shoal: no such file",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": 1}})),
        "claude, exit code 1: continue with the installed shoal: no such file"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "restore_failed",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": 1}})),
        "claude, exit code 1"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "agent_stopped",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": null,
            "cause": {"kind": "signal", "signal": "SIGTERM", "reached": "agent"}}})),
        "claude, its session was terminated"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "review_ready", "review": {"kind": "pr",
            "url": "https://forge.example/team/repo/pulls/2131"}})
        ),
        "pr2131"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "linked", "link": {"kind": "ci",
            "url": "https://forge.example/team/repo/actions/runs/2765", "relation": "related"}})),
        "ci2765 related"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "thread_posted", "thread": {
            "space_number": 3, "item": 2, "name": "Which database?", "sender": "fix",
            "text": "SQLite"}})),
        "s3/t2 Which database?: fix: SQLite"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "alert_sent",
            "alert": {"message": "Rebase onto\nmain", "alerts": [12, 13]}})),
        "12, 13 Rebase onto main"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "thread_forwarded", "thread": {
            "space_number": 3, "item": 2, "name": "Which database?", "sender": "fix",
            "to": "the user", "text": ""}})),
        "s3/t2 Which database?: fix to the user"
    );
    assert_eq!(
        details(serde_json::json!({"kind": "thread_resolved", "thread": {
            "space_number": 3, "item": 2, "name": "Which database?"}})),
        "s3/t2 Which database?: reopened"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "job_ended", "job": {"name": "rust",
            "run": "https://forge.example/team/repo/actions/runs/2765",
            "reason": "its runner outlived its finished run",
            "stopped": [{"pid": 41, "command": "sh -c loop"}, {"pid": 42, "command": "sleep 60"}]}})
        ),
        "rust, ci2765; its runner outlived its finished run; stopped 41 sh -c loop, 42 sleep 60"
    );
    assert_eq!(
        details(
            serde_json::json!({"kind": "job_ended", "job": {"name": "rust",
            "run": "https://forge.example/team/repo/actions/runs/2765",
            "reason": "stopped for critical memory pressure",
            "stopped": [{"pid": 41, "command": "sh -c loop"}], "omitted": 3}})
        ),
        "rust, ci2765; stopped for critical memory pressure; stopped 41 sh -c loop, 3 more"
    );
}

#[test]
fn a_cancel_on_conflict_names_the_pr_its_head_and_the_runs() {
    let cancelled = serde_json::json!({"kind": "ci_cancelled", "cancel": {
        "pr": "https://forge.example/team/repo/pulls/12",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "runs": ["https://forge.example/team/repo/actions/runs/40", "https://forge.example/team/repo/actions/runs/41"]}});
    assert_eq!(details(cancelled), "pr12 at 0123456789ab: ci40, ci41");
}

#[test]
fn a_conversion_names_what_the_space_became() {
    let converted = |record: serde_json::Value| {
        let mut record = record;
        record["kind"] = "converted".into();
        details(record)
    };
    assert_eq!(
        converted(serde_json::json!({})),
        "to a worktree on fix at /fix"
    );
    assert_eq!(
        converted(serde_json::json!({"worktree": {"path": "/fix", "branch": null}})),
        "to a worktree at /fix"
    );
    assert_eq!(
        converted(serde_json::json!({"worktree": null})),
        "out of its worktree"
    );
    assert_eq!(
        converted(serde_json::json!({"handoff": {
            "from": {"agent": "claude", "session": "c1", "integration": "claude"},
            "to": {"agent": "codex", "session": "x1", "integration": "codex"}}})),
        "from claude session c1 to codex session x1"
    );
    assert_eq!(
        converted(serde_json::json!({"mode": "worker"})),
        "to the worker mode"
    );
}

#[test]
fn shoal_s_and_the_forge_s_changes_name_the_item_and_change() {
    let (label, details) = describe(&event(serde_json::json!({"kind": "item_changed",
        "item": {"kind": "pr", "url": "https://forge.example/team/repo/pulls/7", "action": "open"}})));
    assert_eq!((label.as_str(), details.as_str()), ("PR opened", "pr7"));
    let (label, details) = describe(&event(serde_json::json!({"kind": "item_changed",
        "item": {"kind": "pr", "url": "https://forge.example/team/repo/pulls/7",
            "action": "cancel_auto_merge"}})));
    assert_eq!(
        (label.as_str(), details.as_str()),
        ("PR changed", "pr7 cancel auto merge")
    );
    let (label, details) = describe(&event(serde_json::json!({"kind": "item_changed",
        "item": {"kind": "pr", "url": "https://forge.example/team/repo/pulls/7",
            "action": "request_changes"}})));
    assert_eq!(
        (label.as_str(), details.as_str()),
        ("PR changes requested", "pr7")
    );
    let (label, _) = describe(&event(serde_json::json!({"kind": "item_activity",
        "item_activity": {"kind": "issue", "url": "https://forge.example/team/repo/issues/3",
            "update": {"kind": "closed", "message": "Closed"}}})));
    assert_eq!(label, "Issue closed");
}

#[test]
fn a_cleanup_run_shows_its_removals_and_its_failure() {
    let run = |record: serde_json::Value| {
        let mut base = serde_json::json!({"type": "shoal", "id": 1, "created_at": 1,
            "kind": "cleanup_ran"});
        base.as_object_mut()
            .unwrap()
            .extend(record.as_object().unwrap().clone());
        describe(&serde_json::from_value(base).unwrap())
    };
    let (label, details) = run(serde_json::json!({"removed": ["fix", "chat"], "error": "denied"}));
    assert_eq!(label, "Cleanup removed");
    assert_eq!(details, "fix, chat; failed: denied");
    let (label, details) = run(serde_json::json!({"error": "denied"}));
    assert_eq!(label, "Cleanup failed");
    assert_eq!(details, "denied");
}

#[test]
fn a_command_s_run_names_the_estimate_it_was_admitted_at() {
    let gib = 1u64 << 30;
    let ran = |estimate: serde_json::Value| {
        let mut command = serde_json::json!({"command": {"argv": ["cargo", "nextest", "run"]},
            "peak": 7 * gib, "duration_ms": 192_000, "end": "finished"});
        if !estimate.is_null() {
            command["estimate"] = estimate;
        }
        details(serde_json::json!({"kind": "command_ran", "command": command}))
    };
    assert_eq!(
        ran(serde_json::json!({"memory": 6 * gib, "source": "family"})),
        "cargo nextest run: peak 7.0 GiB in 3m 12s, estimate 6.0 GiB from its family's runs"
    );
    let margin = serde_json::json!({"memory": gib, "errors": "own"});
    assert_eq!(
        ran(serde_json::json!({"memory": 6 * gib, "source": "family", "margin": margin})),
        "cargo nextest run: peak 7.0 GiB in 3m 12s, estimate 6.0 GiB: 5.0 GiB from its family's runs, 1.0 GiB margin from its own errors"
    );
    assert_eq!(
        ran(serde_json::Value::Null),
        "cargo nextest run: peak 7.0 GiB in 3m 12s"
    );
}

#[test]
fn a_first_turn_names_its_space_and_shows_its_tokens() {
    let entry: LogEntry = serde_json::from_value(serde_json::json!({
        "type": "turn",
        "id": 9,
        "created_at": 1,
        "space_id": "w",
        "name": "fix",
        "turn": {
            "execution": "e1",
            "session": "s1",
            "number": 0,
            "model": "claude-opus-5-5",
            "responses": 2,
            "tokens": {"uncached": 5, "cache_read": 30_000, "cache_write_5m": 0,
                "cache_write_1h": 1_200, "output": 300, "reasoning": 0},
            "cache_hit": true,
            "context": 31_500,
        },
    }))
    .unwrap();
    assert_eq!(space(&entry), "fix");
    assert_eq!(
        describe(&entry),
        (
            "First turn".to_owned(),
            "claude-opus-5-5: 5 uncached, 30k cache reads, 1.2k cache writes, 300 output, \
             cache hit on first request"
                .to_owned()
        )
    );
}

#[test]
fn a_stopped_command_s_run_names_why_shoal_stopped_it() {
    let ran = |stop: serde_json::Value| {
        let mut command = serde_json::json!({"command": {"named": "test"},
            "peak": 1u64 << 30, "duration_ms": 60_000, "end": "stopped"});
        if !stop.is_null() {
            command["stop"] = stop;
        }
        details(serde_json::json!({"kind": "command_ran", "command": command}))
    };
    assert_eq!(
        ran(
            serde_json::json!({"cause": "protection", "reading": {"signal": "in_use",
            "of": "machine", "value": 96.5, "threshold": 95}})
        ),
        "test: peak 1.0 GiB in 1m 0s, stopped: load protection, the machine's memory in use at 96.5%, past 95%"
    );
    assert_eq!(
        ran(
            serde_json::json!({"cause": "displaced", "by": {"work": "ci_job",
            "space": {"id": "s", "name": "fix-login", "worktree": {}}}})
        ),
        "test: peak 1.0 GiB in 1m 0s, stopped: a CI job of fix-login took its memory"
    );
    assert_eq!(
        ran(serde_json::json!({"cause": "displaced", "by": {"work": "seed_build"}})),
        "test: peak 1.0 GiB in 1m 0s, stopped: a seed build took its memory"
    );
    assert_eq!(
        ran(serde_json::json!({"cause": "displaced"})),
        "test: peak 1.0 GiB in 1m 0s, stopped: higher-ranked work took its memory"
    );
    assert_eq!(
        ran(serde_json::json!({"cause": "long_pause"})),
        "test: peak 1.0 GiB in 1m 0s, stopped: its pause outlasted its limit"
    );
    assert_eq!(
        ran(serde_json::Value::Null),
        "test: peak 1.0 GiB in 1m 0s, stopped"
    );
}

#[test]
fn an_agent_s_protection_stop_names_the_reading_that_fired() {
    assert_eq!(
        details(serde_json::json!({"kind": "agent_stopped",
            "agent": {"name": "claude", "execution_id": "e", "exit_code": null,
            "cause": {"kind": "pressure", "load": "memory", "reading": {"signal": "full_stall",
                "of": "work", "value": 12.0, "threshold": 10}}}})),
        "claude, critical memory pressure: Shoal's work's full memory stall at 12.0%, past 10%"
    );
}

#[test]
fn a_predicted_command_s_run_names_the_least_it_was_counted_at() {
    let command = serde_json::json!({"command": {"named": "test"},
        "peak": 4u64 << 30, "duration_ms": 60_000, "end": "finished",
        "predicted": {"least": 1u64 << 30, "from": 3}});
    assert_eq!(
        details(serde_json::json!({"kind": "command_ran", "command": command})),
        "test: peak 4.0 GiB in 1m 0s, counted down to 1.0 GiB as predicted from 3 earlier runs"
    );
}
