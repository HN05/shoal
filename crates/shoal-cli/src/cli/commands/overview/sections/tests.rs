use shoal_protocol::config::permissions::{PermissionKey, Permissions, PermissionsConfig};
use shoal_protocol::model::CleanupReason;
use shoal_protocol::time::UnixTime;

use super::*;

#[test]
fn cleanup_names_when_its_grace_period_ends() {
    let cleanup = Cleanup {
        reason: CleanupReason::Held,
        at: Some(UnixTime::from_seconds(1_795_900_000)),
        completion: None,
        error: None,
    };
    let lines = cleanup_lines(&cleanup, Palette::stdout(true));
    assert!(lines[1].starts_with("grace period ends at "), "{lines:?}");
}

#[test]
fn each_permission_names_its_value_and_where_it_comes_from() {
    let permissions = Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS);
    let (value, from) = permissions.get(PermissionKey::Push);
    let lines = permission_lines(&permissions);
    let push = lines.iter().find(|line| line.starts_with("push "));
    let words = push.map(|line| line.split_whitespace().collect::<Vec<_>>());
    let from = from.to_string();
    assert_eq!(words, Some(vec!["push", value, from.as_str()]), "{lines:?}");
}

#[test]
fn progress_numbers_its_steps_and_marks_the_current_one() {
    let progress: shoal_protocol::progress::Progress = serde_json::from_value(serde_json::json!({
        "status": "Reproduced",
        "steps": [
            {"name": "Reproduce", "done": true, "blockers": []},
            {"name": "Fix", "done": false, "blockers": []},
        ],
        "current": 2,
        "updated_at": 0,
    }))
    .unwrap();
    let lines = progress_lines(Some(&progress), Palette::stdout(true));
    assert_eq!(
        lines,
        ["Reproduced", "1. [x] Reproduce", "2. [ ] Fix  (current)"]
    );
}

#[test]
fn a_diff_page_ends_with_where_the_next_starts() {
    let page = DiffPage {
        files: vec![shoal_protocol::sections::FilePatch {
            path: "src/a.rs".into(),
            patch: "diff --git a/src/a.rs b/src/a.rs\n+new\n".into(),
        }],
        total: 3,
        next: Some("src/a.rs".into()),
    };
    let lines = diff_lines(&page);
    assert_eq!(
        lines.last().unwrap(),
        "1 of 3 files shown; more with --after src/a.rs"
    );
}

#[test]
fn a_job_shows_how_long_it_ran_or_since_when_it_runs() {
    let job = |started: Option<&str>, finished: Option<&str>| -> RunJob {
        serde_json::from_value(serde_json::json!({
            "id": 1, "name": "test", "state": "finished",
            "started_at": started, "finished_at": finished,
        }))
        .unwrap()
    };
    let finished = job(Some("2026-12-12T10:00:00Z"), Some("2026-12-12T10:02:05Z"));
    assert_eq!(job_time(&finished), "test  125s");
    let running = job(Some("2026-12-12T10:00:00Z"), None);
    assert!(
        job_time(&running).starts_with("test  running since "),
        "{}",
        job_time(&running)
    );
    assert_eq!(job_time(&job(None, None)), "test  finished");
}

#[test]
fn a_diff_cursor_with_a_space_is_quoted_for_the_shell() {
    let page = DiffPage {
        files: Vec::new(),
        total: 2,
        next: Some("src/my file.rs".into()),
    };
    assert_eq!(
        diff_lines(&page).last().unwrap(),
        "0 of 2 files shown; more with --after 'src/my file.rs'"
    );
}

#[test]
fn a_thread_diff_cut_to_its_page_says_so() {
    let diff = serde_json::json!({
        "added": 1, "added_lines": ["new"], "author": "agent", "before": 3,
        "commit": "a".repeat(40), "cut": true, "execution": "e1", "kind": "text",
        "latest": {"lines": {"end": 3, "start": 3}, "path": "/src/repo/a.rs"},
        "made_at": 1795900000, "number": 3,
        "original": {"blob": "blob 0", "path": "/src/repo/a.rs"},
        "removed": 1, "removed_lines": ["old"],
        "space": {"id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96", "name": "fix", "number": 3},
        "state": "unchanged", "thread": {"item": 3, "number": "3.3", "space_number": 3},
    });
    let content = Content::ThreadDiff {
        diffs: vec![serde_json::from_value(diff).unwrap()],
    };
    let lines = lines(&content, Palette::stdout(true));
    assert_eq!(lines.last().map(String::as_str), Some("…"), "{lines:?}");
}

#[test]
fn a_log_tail_says_it_shows_the_end_of_the_log() {
    let log = serde_json::json!({
        "name": "test", "text": "error: boom\n", "truncated": true,
        "url": "https://git.example.com/owner/repo/actions/runs/7",
    });
    let content = Content::RunLog {
        logs: vec![serde_json::from_value(log).unwrap()],
    };
    let lines = lines(&content, Palette::stdout(true));
    assert!(
        lines.iter().any(|line| line.contains("end of the log")),
        "{lines:?}"
    );
}

#[test]
fn commits_the_forge_cut_at_its_limit_say_the_pr_may_have_more() {
    let commit = serde_json::json!({"id": "a".repeat(40), "subject": "Fix", "author": "agent"});
    let listed = serde_json::json!({"commits": [commit], "limit": 1});
    let content = Content::Commit(serde_json::from_value(listed).unwrap());
    let lines = lines(&content, Palette::stdout(true));
    assert!(
        lines
            .last()
            .is_some_and(|line| line.contains("at most 1 commits")),
        "{lines:?}"
    );
}

#[test]
fn inherited_labels_say_so() {
    let label = |name: &str, source| shoal_protocol::forge::conventions::labels::Label {
        name: name.into(),
        description: "Meaning".into(),
        color: "#d73a4a".into(),
        exclusive: false,
        source,
    };
    let labels = Content::Label {
        labels: vec![
            label("bug", LabelSource::Repository),
            label("area/cli", LabelSource::Inherited),
        ],
    };
    assert_eq!(
        lines(&labels, Palette::stdout(true)),
        ["bug  Meaning", "area/cli (inherited)  Meaning"]
    );
}
