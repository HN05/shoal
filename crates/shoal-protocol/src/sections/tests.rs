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
    let conflict = Content::Conflicts {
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
        Content::Blockers {
            blockers: Vec::new(),
        },
        Content::Log {
            entries: Vec::new(),
        },
        Content::Conflicts { check: None },
        Content::Leases(Box::default()),
        Content::Permissions {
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

fn chat_status() -> crate::status::SpaceStatus {
    use crate::status::{Attention, SpaceDetail, SpaceStatus};
    let path = std::path::Path::new("/work/chat");
    SpaceStatus {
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
        cleanup_reason: CleanupReason::WaitingThread,
        cleanup_at: None,
        cleanup_error: None,
        jobs: Vec::new(),
        waiting_jobs: Vec::new(),
        queued_agent: None,
        turn_retry: None,
        proxy_retry: None,
        machine: None,
        tokens: None,
        conversion: None,
        running_units: Vec::new(),
    }
}

#[test]
fn a_chat_s_usage_holds_the_executions_its_status_lacks() {
    let executions = vec![crate::test_support::execution("e1", "chat")];
    let sections = Content::of_status(chat_status(), executions, SpaceSessions::default());
    let usage = sections.iter().find_map(|content| match content {
        Content::Usage(usage) => Some(usage),
        _ => None,
    });
    assert_eq!(usage.map(|usage| usage.executions.len()), Some(1));
}

#[test]
fn cleanup_holds_the_pr_watch_that_keeps_the_space() {
    let watch = crate::links::pr::Registration {
        kind: crate::links::pr::RegistrationKind::Acknowledgement {
            head: "a".repeat(40).parse().unwrap(),
        },
        error: None,
    };
    let status = crate::status::SpaceStatus {
        pr_cleanup: Some(watch.clone()),
        ..chat_status()
    };
    let sections = Content::of_status(status, Vec::new(), SpaceSessions::default());
    let cleanup = sections.iter().find_map(|content| match content {
        Content::Cleanup(cleanup) => Some(cleanup),
        _ => None,
    });
    assert_eq!(
        cleanup.and_then(|cleanup| cleanup.pr_watch.as_ref()),
        Some(&watch)
    );
}

#[test]
fn jobs_note_those_that_failed() {
    let job =
        |state: &str| serde_json::from_value(json!({"id": 1, "name": "test", "state": state}));
    let jobs = vec![job("failed").unwrap(), job("finished").unwrap()];
    let Some(Summary::Count { count, noted }) = (Content::Jobs { jobs }).summary() else {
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

#[test]
fn a_chat_s_session_names_the_chat_mode_it_runs_in_without_a_recorded_one() {
    let sections = Content::of_status(chat_status(), Vec::new(), SpaceSessions::default());
    let session = sections.iter().find_map(|content| match content {
        Content::Sessions(session) => Some(session),
        _ => None,
    });
    let mode = session.and_then(|session| session.mode.clone());
    assert_eq!(mode, Some(crate::config::modes::ModeName::CHAT));
}

fn worktree_status() -> crate::status::WorktreeStatus {
    let path = std::path::Path::new("/work/fix-login");
    crate::status::WorktreeStatus {
        workspace: crate::test_support::workspace("ws-7", "repo", "fix-login", path),
        executions: Vec::new(),
        places: Vec::new(),
        ports: Vec::new(),
        resources: Vec::new(),
        simulators: Vec::new(),
        containers: None,
        setup_finished: false,
        diff: None,
        diff_error: None,
        leftover_count: 0,
        leftovers: Vec::new(),
        sync: None,
        changed_on_both_sides: None,
        readers: Vec::new(),
    }
}

fn setup_of(worktree: crate::status::WorktreeStatus) -> Option<Setup> {
    let status = crate::status::SpaceStatus {
        space: crate::status::SpaceDetail::Workspace(Box::new(worktree)),
        ..chat_status()
    };
    SpaceFields::of(&status)
        .worktree
        .map(|worktree| worktree.setup)
}

#[test]
fn setup_is_skipped_finished_waiting_or_running() {
    assert_eq!(setup_of(worktree_status()), Some(Setup::Running));
    let finished = crate::status::WorktreeStatus {
        setup_finished: true,
        ..worktree_status()
    };
    assert_eq!(setup_of(finished), Some(Setup::Finished));
    let mut waiting = worktree_status();
    waiting.workspace.preparation_waits = Some(crate::model::PreparationWait::Disk);
    let waits = crate::model::PreparationWait::Disk;
    assert_eq!(setup_of(waiting), Some(Setup::Waiting { waits }));
    let mut skipped = worktree_status();
    skipped.workspace.setup_skipped = true;
    skipped.workspace.preparation_waits = Some(crate::model::PreparationWait::Disk);
    assert_eq!(setup_of(skipped), Some(Setup::Skipped));
}

#[test]
fn a_chat_s_fields_keep_the_worktrees_it_reads_but_not_the_root_parent() {
    let mut status = chat_status();
    let crate::status::SpaceDetail::Chat { chat } = &mut status.space else {
        unreachable!("chat_status builds a chat");
    };
    let root = shoal_ids::space_ids::SpaceId::ROOT;
    chat.parent = Some(serde_json::from_value(json!({"id": root, "name": "root"})).unwrap());
    chat.accesses = serde_json::from_value(json!([
        {"worktree": {"id": "d", "number": 2, "path": "/work/docs"}, "access": "read"},
        {"worktree": {"id": "own", "number": 3, "path": "/work/own"}, "access": "write"},
    ]))
    .unwrap();
    let fields = SpaceFields::of(&status);
    assert_eq!(fields.parent, None);
    let reads: Vec<String> = fields.reads.iter().map(|access| access.name()).collect();
    assert_eq!(reads, ["worktree 2"]);
    assert!(fields.worktree.is_none());
}

#[test]
fn a_session_section_with_an_agent_state_but_no_sessions_still_sums_up() {
    assert!(Content::Sessions(Box::default()).summary().is_none());
    let queued = Sessions {
        queued: Some(
            serde_json::from_value(json!({
                "id": "e1", "kind": "launch", "repository_id": "r", "name": "ui",
                "agent": "claude", "issue_title": null, "state": "queued", "position": 3,
                "created_at": 0, "space_id": null,
            }))
            .unwrap(),
        ),
        ..Sessions::default()
    };
    let summary = Content::Sessions(Box::new(queued)).summary();
    assert_eq!(text(summary).as_deref(), Some("no sessions yet"));
}

fn unread(section: Section, code: ErrorCode, error: &str) -> SectionSummary {
    SectionSummary {
        section,
        summary: Summary::Unread {
            code,
            error: error.into(),
        },
    }
}

fn counted(section: Section) -> SectionSummary {
    SectionSummary {
        section,
        summary: Summary::Count { count: 2, noted: 0 },
    }
}

#[test]
fn a_failure_several_sections_share_is_named_once_and_a_distinct_one_stays_in_place() {
    let offline = "s12 runs on m3, which is offline";
    let summaries = vec![
        unread(Section::Progress, ErrorCode::MachineUnreachable, offline),
        counted(Section::Files),
        unread(
            Section::Log,
            ErrorCode::OperationFailed,
            "the log is locked",
        ),
        unread(Section::Diff, ErrorCode::MachineUnreachable, offline),
    ];
    let (sections, unread) = SectionSummary::grouped(summaries);
    let kept: Vec<_> = sections.iter().map(|summary| summary.section).collect();
    assert_eq!(kept, [Section::Files, Section::Log]);
    assert_eq!(
        unread,
        [UnreadSections {
            sections: vec![Section::Progress, Section::Diff],
            code: ErrorCode::MachineUnreachable,
            error: offline.into(),
        }]
    );
}

#[test]
fn the_same_message_under_another_code_is_another_failure() {
    let summaries = vec![
        unread(Section::Progress, ErrorCode::ScopeDenied, "refused"),
        unread(Section::Log, ErrorCode::NotFound, "refused"),
    ];
    let (sections, unread) = SectionSummary::grouped(summaries);
    assert_eq!(sections.len(), 2);
    assert_eq!(unread, []);
}
