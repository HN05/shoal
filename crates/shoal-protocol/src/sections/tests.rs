use serde_json::json;

use super::*;

fn progress(status: Option<&str>, done: &[bool]) -> Content {
    let steps: Vec<_> = (done.iter())
        .map(|done| json!({"name": "step", "done": done, "blockers": []}))
        .collect();
    let progress = json!({"status": status, "steps": steps, "current": null, "updated_at": 0});
    Content::Progress {
        progress: Some(serde_json::from_value(progress).unwrap()),
    }
}

fn text(summary: Option<Summary>) -> Option<String> {
    match summary {
        Some(Summary::Text { text }) => Some(text),
        other => panic!("{other:?}"),
    }
}

#[test]
fn progress_sums_up_as_its_status_line_else_its_steps() {
    let status = progress(Some("Reproduced"), &[true, false]);
    assert_eq!(text(status.summary()).as_deref(), Some("Reproduced"));
    let steps = progress(None, &[true, false, false]);
    assert_eq!(text(steps.summary()).as_deref(), Some("1/3 steps"));
    assert!(progress(None, &[]).summary().is_none());
}

#[test]
fn conflicts_count_each_path_once_and_note_the_conflicting_files() {
    let check = json!({
        "workspace_id": "w1",
        "target": "main",
        "target_commit": "a".repeat(40),
        "head": "b".repeat(40),
        "conflicts": true,
        "files": ["src/a.rs", "migrations/7.sql"],
        "changed_on_both_sides": ["migrations/7.sql", "migrations/8.sql"],
    });
    let conflict = Content::Conflict {
        check: Some(serde_json::from_value(check).unwrap()),
    };
    let Some(Summary::Count { count, noted }) = conflict.summary() else {
        panic!("a conflict counts its files");
    };
    assert_eq!((count, noted), (3, 2));
}

#[test]
fn an_empty_section_has_no_summary() {
    let empty = [
        Content::Blocker {
            blockers: Vec::new(),
        },
        Content::Log {
            entries: Vec::new(),
        },
        Content::Conflict { check: None },
        Content::Lease(Box::default()),
        Content::Permission {
            permissions: None,
            error: None,
        },
    ];
    for content in empty {
        assert!(content.summary().is_none(), "{content:?}");
    }
}

#[test]
fn usage_with_processes_left_running_shows_after_every_execution_exits() {
    let usage = SpaceUsage {
        leftover_count: 2,
        ..SpaceUsage::default()
    };
    let Some(Summary::Count { count, noted }) = Content::Usage(Box::new(usage)).summary() else {
        panic!("processes left running are usage");
    };
    assert_eq!((count, noted), (0, 2));
    assert!(Content::Usage(Box::default()).summary().is_none());
}

#[test]
fn a_chat_s_usage_holds_the_executions_its_status_lacks() {
    use crate::status::{Attention, SpaceDetail, SpaceStatus};
    let path = std::path::Path::new("/work/chat");
    let status = SpaceStatus {
        space: SpaceDetail::Chat {
            chat: Box::new(crate::test_support::chat("chat", None, "chat", path)),
        },
        issues: Vec::new(),
        completion: None,
        pr_cleanup: None,
        attention: Attention {
            unread_notifications: 0,
            waiting_threads: 0,
            pending_approvals: 0,
            attached_files: 0,
        },
        prs: Vec::new(),
        issue_states: Vec::new(),
        permissions: None,
        permissions_error: None,
        cleanup_reason: CleanupReason::Held,
        cleanup_at: None,
        jobs: Vec::new(),
        waiting_jobs: Vec::new(),
        queued_agent: None,
        turn_retry: None,
        proxy_retry: None,
        machine: None,
        tokens: None,
    };
    let executions = vec![crate::test_support::execution("e1", "chat")];
    let sections = Content::of_status(status, executions);
    let usage = sections.iter().find_map(|content| match content {
        Content::Usage(usage) => Some(usage),
        _ => None,
    });
    assert_eq!(usage.map(|usage| usage.executions.len()), Some(1));
}

#[test]
fn jobs_note_those_that_failed() {
    let job =
        |state: &str| serde_json::from_value(json!({"id": 1, "name": "test", "state": state}));
    let jobs = vec![job("failed").unwrap(), job("finished").unwrap()];
    let Some(Summary::Count { count, noted }) = (Content::Job { jobs }).summary() else {
        panic!("jobs count");
    };
    assert_eq!((count, noted), (2, 1));
}

#[test]
fn a_config_counts_its_files_and_a_run_s_usage_its_running_jobs() {
    let config = Content::Config {
        global: "/home/user/.config/shoal/config.toml".into(),
        repository: Some("/src/shoal/.shoal/config.toml".into()),
        worktree: None,
    };
    let Some(Summary::Count { count, .. }) = config.summary() else {
        panic!("a config counts its files");
    };
    assert_eq!(count, 2);
    let job = |finished: Option<&str>| {
        let job = json!({"id": 1, "name": "test", "state": "running",
            "started_at": "2026-12-12T10:00:00Z", "finished_at": finished});
        serde_json::from_value(job).unwrap()
    };
    let usage = Content::RunUsage {
        jobs: vec![job(None), job(Some("2026-12-12T10:01:00Z"))],
    };
    assert_eq!(text(usage.summary()).as_deref(), Some("2 jobs, 1 running"));
}
