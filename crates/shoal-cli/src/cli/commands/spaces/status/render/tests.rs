use std::{path::Path, time::Duration};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shoal_protocol::{
    config::permissions::{PermissionKey, Permissions, PermissionsConfig},
    model::CleanupReason,
    status::{Attention, DiffSummary},
    test_support,
};

use super::*;
use shoal_protocol::space_state::SpaceState;
use shoal_protocol::test_support::states;

const NOW: UnixTime = UnixTime::from_seconds(1_800_000_000);

fn from<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn workspace_view() -> StatusView {
    let path = Path::new("/work/fix-login");
    let mut workspace = test_support::workspace("ws-7", "repo", "fix-login", path);
    workspace.number = 7.into();
    view(SpaceDetail::Workspace(Box::new(WorktreeStatus {
        workspace,
        executions: Vec::new(),
        places: Vec::new(),
        ports: Vec::new(),
        resources: Vec::new(),
        simulators: Vec::new(),
        containers: None,
        setup_finished: true,
        diff: None,
        diff_error: None,
        cleanup_error: None,
        leftover_count: 0,
        leftovers: Vec::new(),
        sync: None,
        changed_on_both_sides: None,
        readers: Vec::new(),
    })))
}

fn chat_view() -> StatusView {
    let mut chat = test_support::chat("notes", Some("repo"), "plan", Path::new("/repo"));
    chat.number = 8.into();
    view(SpaceDetail::Chat {
        chat: Box::new(chat),
    })
}

fn view(space: SpaceDetail) -> StatusView {
    StatusView {
        status: SpaceStatus {
            space,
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
            cleanup_reason: CleanupReason::AgentRunning,
            cleanup_at: None,
            jobs: Vec::new(),
            waiting_jobs: Vec::new(),
            queued_agent: None,
            turn_retry: None,
            proxy_retry: None,
            machine: None,
            tokens: None,
        },
        sessions: Vec::new(),
        sessions_error: None,
        transcripts: Vec::new(),
        transcripts_error: None,
    }
}

fn worktree(view: &mut StatusView) -> &mut WorktreeStatus {
    match &mut view.status.space {
        SpaceDetail::Workspace(status) => status,
        SpaceDetail::Chat { .. } => panic!("the view is a chat's"),
    }
}

fn chat_space(view: &mut StatusView) -> &mut Space {
    match &mut view.status.space {
        SpaceDetail::Chat { chat } => chat,
        SpaceDetail::Workspace(_) => panic!("the view is a workspace's"),
    }
}

fn shown(view: &StatusView) -> String {
    status_text(view, Palette::stdout(true), NOW)
}

fn fields<'a>(text: &'a str, label: &str) -> Vec<&'a str> {
    (text.lines())
        .filter_map(|line| line.strip_prefix(label))
        .map(str::trim)
        .collect()
}

fn field<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    fields(text, label).into_iter().next()
}

fn below<'a>(text: &'a str, label: &str) -> Vec<&'a str> {
    below_line(text, |line| line.starts_with(label))
}

fn below_line(text: &str, heads: impl Fn(&str) -> bool) -> Vec<&str> {
    (text.lines())
        .skip_while(|line| !heads(line))
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .map(str::trim)
        .collect()
}

#[test]
fn a_workspace_shows_its_record() {
    let mut view = workspace_view();
    let status = worktree(&mut view);
    status.workspace.mode = Some(from(json!("worker")));
    status.workspace.holds = from(json!([{
        "name": "review", "reason": "waits for design", "placed_by": "user",
        "space_id": "ws-7", "created_at": 0,
    }]));
    let text = shown(&view);
    assert_eq!(text.lines().next(), Some("fix-login  ready"), "{text}");
    assert_eq!(field(&text, "Number:"), Some("s7"));
    assert_eq!(field(&text, "Mode:"), Some("worker"));
    assert_eq!(field(&text, "Path:"), Some("/work/fix-login"));
    assert_eq!(field(&text, "Branch:"), Some("fix-login"));
    assert_eq!(field(&text, "At:"), None);
    assert_eq!(field(&text, "Holds:"), Some("1"));
    assert_eq!(below(&text, "Holds:"), ["review (waits for design)"]);
    for absent in [
        "Copied from:",
        "Disposable:",
        "Job:",
        "Error:",
        "Last sync:",
    ] {
        assert_eq!(field(&text, absent), None, "{text}");
    }
}

#[test]
fn a_workspace_at_a_commit_shows_the_commit_instead_of_a_branch() {
    let mut view = workspace_view();
    let commit = "0123456789abcdef0123456789abcdef01234567";
    worktree(&mut view).workspace.head = from(json!({"at": {"commit": commit}}));
    let text = shown(&view);
    assert_eq!(field(&text, "Branch:"), None);
    let at = field(&text, "At:").unwrap_or_default();
    assert!(at.contains("0123456"), "{text}");
}

#[test]
fn a_copy_names_its_source_and_checkpoint() {
    let mut view = workspace_view();
    worktree(&mut view).workspace.copied_from = Some(from(json!({
        "workspace": {"id": "ws-3", "name": "api", "branch": "api-part"},
        "checkpoint": 2, "commit": "abc", "head": "abc", "index": "idx", "starting_checkpoint": 1,
    })));
    let text = shown(&view);
    assert_eq!(
        field(&text, "Copied from:"),
        Some("api (api-part) (checkpoint 2)")
    );

    worktree(&mut view).workspace.copied_from = Some(from(json!({
        "workspace": null, "commit": "abc", "head": "abc", "index": "idx", "starting_checkpoint": 1,
    })));
    let text = shown(&view);
    assert_eq!(field(&text, "Copied from:"), Some("a removed workspace"));
}

#[test]
fn setup_shows_whether_it_was_skipped_finished_or_waits() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Setup:"), Some("finished"));

    let status = worktree(&mut view);
    status.setup_finished = false;
    assert_eq!(field(&shown(&view), "Setup:"), Some("in progress"));

    let status = worktree(&mut view);
    status.workspace.preparation_waits =
        Some(from(json!({"for": "blockers", "blocked_by": ["#12"]})));
    assert_eq!(field(&shown(&view), "Setup:"), Some("waiting for #12"));

    worktree(&mut view).workspace.setup_skipped = true;
    assert_eq!(field(&shown(&view), "Setup:"), Some("skipped"));
}

#[test]
fn changes_count_files_and_lines_or_say_why_they_are_unavailable() {
    let mut view = workspace_view();
    worktree(&mut view).diff_error = Some("git diff failed".into());
    let text = shown(&view);
    assert_eq!(field(&text, "Changes:"), Some("unavailable"));
    assert_eq!(below(&text, "Changes:"), ["git diff failed"]);

    let diff = |files_changed| DiffSummary {
        files_changed,
        insertions: 5,
        deletions: 2,
    };
    worktree(&mut view).diff = Some(diff(1));
    assert_eq!(field(&shown(&view), "Changes:"), Some("1 file, +5 -2"));
    worktree(&mut view).diff = Some(diff(3));
    let text = shown(&view);
    assert_eq!(field(&text, "Changes:"), Some("3 files, +5 -2"));
    assert_eq!(below(&text, "Changes:"), Vec::<&str>::new());
}

#[test]
fn files_changed_on_both_sides_name_the_target() {
    let mut view = workspace_view();
    worktree(&mut view).diff = Some(DiffSummary {
        files_changed: 1,
        insertions: 1,
        deletions: 0,
    });
    let changed = |files: &[&str]| {
        Some(Box::new(from(json!({
            "target": "main", "target_commit": "abc", "head": "def", "files": files,
        }))))
    };
    worktree(&mut view).changed_on_both_sides = changed(&[]);
    assert_eq!(below(&shown(&view), "Changes:"), Vec::<&str>::new());

    worktree(&mut view).changed_on_both_sides = changed(&["a.sql", "b.sql"]);
    let text = shown(&view);
    let lines = below(&text, "Changes:");
    assert!(
        lines.len() == 1 && lines[0].contains("main") && lines[0].ends_with("a.sql, b.sql"),
        "{text}"
    );
}

#[test]
fn sync_shows_when_it_last_synced_and_the_first_line_of_its_failure() {
    let mut view = workspace_view();
    worktree(&mut view).sync = Some(from(json!({"repository_id": "repo"})));
    let text = shown(&view);
    assert_eq!(field(&text, "Last sync:"), Some("none"));
    assert_eq!(below(&text, "Last sync:"), Vec::<&str>::new());

    let synced = NOW - Duration::from_secs(600);
    let failing = NOW - Duration::from_secs(60);
    worktree(&mut view).sync = Some(from(json!({
        "repository_id": "repo", "synced_at": synced, "failing_since": failing,
        "error": "fetch failed\nremote: try again",
    })));
    let text = shown(&view);
    let synced_ago = synced.local_ago(NOW);
    assert_eq!(field(&text, "Last sync:"), Some(synced_ago.as_str()));
    let lines = below(&text, "Last sync:");
    assert!(
        lines.len() == 1
            && lines[0].contains(&failing.local_ago(NOW))
            && lines[0].ends_with(": fetch failed"),
        "{text}"
    );
}

#[test]
fn a_ci_job_workspace_shows_its_job_run_and_error() {
    let mut view = workspace_view();
    let run = "https://forge.example/team/repo/actions/runs/2765";
    let status = worktree(&mut view);
    status.workspace.disposable = true;
    status.workspace.error = Some("runner went away".into());
    status.workspace.job = Some(from(json!({
        "job": {"handle": "h", "id": 3, "labels": [], "name": "test", "run": 2765},
        "run": {"commit": "abc", "trigger": {"pull": {"number": 12}}, "url": run},
    })));
    let text = shown(&view);
    assert_eq!(field(&text, "Disposable:"), Some("yes"));
    let job = field(&text, "Job:").unwrap_or_default();
    assert!(job.contains("test") && job.contains("pr12"), "{text}");
    assert_eq!(field(&text, "Run:"), Some(run));
    assert_eq!(field(&text, "Error:"), Some("runner went away"));
}

#[test]
fn a_workspace_names_the_spaces_around_it() {
    let mut view = workspace_view();
    let status = worktree(&mut view);
    status.workspace.base_worktree = Some(from(json!({
        "id": "b", "number": 2, "path": "/work/api", "branch": "api",
        "writers": [{"id": "b", "number": 12, "name": "api"}],
    })));
    status.workspace.stacked_worktrees = from(json!([
        {"id": "s", "number": 5, "path": "/work/ui", "branch": "ui-part",
            "writers": [{"id": "s", "number": 14, "name": "ui"}]},
        {"id": "t", "number": 6, "path": "/work/tidy"},
    ]));
    status.workspace.parent = Some(from(json!({"id": "p", "name": "Plan"})));
    status.workspace.children = from(json!([
        {"id": "c1", "name": "docs", "worktree": {"branch": "docs"}},
        {"id": "c2", "name": "Review"},
    ]));
    status.readers = from(json!([
        {"id": "h1", "name": "Ask"},
        {"id": "h2", "name": "Read"},
    ]));
    status.workspace.accesses = from(json!([
        {"worktree": {"id": "d", "number": 2, "path": "/work/docs"}, "access": "read",
            "writers": [{"id": "d", "number": 4, "name": "docs"}]},
        {"worktree": {"id": "own", "number": 3, "path": "/work/own"}, "access": "write"},
    ]));
    let text = shown(&view);
    assert_eq!(
        field(&text, "Base worktree:"),
        Some("2 on api, written by s12 api")
    );
    assert_eq!(
        field(&text, "Stacked worktrees:"),
        Some("5 on ui-part, written by s14 ui; 6")
    );
    assert_eq!(field(&text, "Parent space:"), Some("Plan (chat)"));
    assert_eq!(field(&text, "Child spaces:"), Some("docs, Review (chat)"));
    assert_eq!(field(&text, "Readers:"), Some("Ask, Read"));
    assert_eq!(field(&text, "Reads:"), Some("docs"));
}

#[test]
fn a_chat_shows_its_agent_mode_and_reads_without_a_worktree_s_sections() {
    let mut view = chat_view();
    let chat = chat_space(&mut view);
    chat.agent = Some(from(json!("claude")));
    chat.accesses = from(json!([
        {"worktree": {"id": "ws-7", "number": 1, "path": "/work/fix-login"}, "access": "read",
            "writers": [{"id": "ws-7", "number": 7, "name": "fix-login"}]},
    ]));
    let text = shown(&view);
    let heading = text.lines().next().unwrap_or_default();
    assert!(heading.starts_with("notes  "), "{text}");
    assert_eq!(field(&text, "Number:"), Some("s8"));
    assert_eq!(field(&text, "Agent:"), Some("claude"));
    assert_eq!(field(&text, "Mode:"), Some("plan"));
    assert_eq!(field(&text, "Reads:"), Some("fix-login"));
    assert_eq!(field(&text, "Holds:"), Some("0"));
    let worktree_sections = [
        "Path:",
        "Branch:",
        "Setup:",
        "Changes:",
        "Executions:",
        "Usage:",
        "Leftovers:",
        "Ports:",
        "Simulators:",
        "Resources:",
    ];
    for absent in worktree_sections {
        assert_eq!(field(&text, absent), None, "{text}");
    }
    // A stopped chat's agent reports no state.
    assert_eq!(field(&text, "Agent state:"), None);
    assert_eq!(field(&text, "Sessions:"), Some("0"));
}

#[test]
fn a_running_chat_shows_its_agent_state() {
    let mut view = chat_view();
    let chat = chat_space(&mut view);
    chat.space_state = SpaceState::of(&states::running(None));
    let text = shown(&view);
    assert_eq!(field(&text, "Agent state:"), Some("none"));

    let working = states::running(Some(crate::state::AgentState::Working));
    chat_space(&mut view).space_state = SpaceState::of(&working);
    let text = shown(&view);
    let state = field(&text, "Agent state:").unwrap_or_default();
    assert_ne!(state, "none", "{text}");
}

#[test]
fn a_task_space_shows_its_task_without_an_agent_s_sections() {
    let mut view = chat_view();
    chat_space(&mut view).instead.task = Some(SpaceTask::SeedBuild);
    let text = shown(&view);
    assert_eq!(field(&text, "Number:"), Some("s8"));
    assert_eq!(field(&text, "Task:"), Some("seed build"));
    for absent in ["Mode:", "Sessions:", "Holds:", "Permissions:"] {
        assert_eq!(field(&text, absent), None, "{text}");
    }
}

#[test]
fn a_disposable_chat_says_so() {
    let mut view = chat_view();
    assert_eq!(field(&shown(&view), "Disposable:"), None);

    chat_space(&mut view).disposable = true;

    assert_eq!(field(&shown(&view), "Disposable:"), Some("yes"));
}

#[test]
fn executions_show_the_child_pid_else_the_wrapper_s() {
    let mut view = workspace_view();
    let mut with_child = test_support::execution("ex-1", "ws-7");
    with_child.wrapper = Some(from(json!({"pid": 100, "birth": "b"})));
    with_child.child = Some(from(json!({"pid": 101, "birth": "b"})));
    let mut wrapped = test_support::execution("ex-2", "ws-7");
    wrapped.wrapper = Some(from(json!({"pid": 200, "birth": "b"})));
    let bare = test_support::execution("ex-3", "ws-7");
    worktree(&mut view).executions = vec![with_child, wrapped, bare];
    let text = shown(&view);
    assert_eq!(field(&text, "Executions:"), Some("3"));
    let lines = below(&text, "Executions:");
    assert_eq!(lines.len(), 3, "{text}");
    assert!(
        lines[0].starts_with("ex-1") && lines[0].ends_with("pid 101"),
        "{text}"
    );
    assert!(lines[1].ends_with("pid 200"), "{text}");
    assert!(!lines[2].contains("pid"), "{text}");
}

#[test]
fn usage_and_leftovers_count_processes_beyond_those_listed() {
    let mut view = workspace_view();
    let text = shown(&view);
    assert_eq!(field(&text, "Usage:"), Some("none"));
    assert_eq!(field(&text, "Leftovers:"), Some("0"));

    let status = worktree(&mut view);
    status.workspace.usage = Some(from(json!({"memory_bytes": 0, "processes": 1})));
    status.leftover_count = 3;
    status.leftovers = from(json!([
        {"pid": 41, "command": "cargo test", "started_at": 0},
        {"pid": 42, "command": "sleep 60", "started_at": 0},
    ]));
    let text = shown(&view);
    let usage = field(&text, "Usage:").unwrap_or_default();
    assert!(usage.ends_with(", 1 process"), "{text}");
    assert_eq!(field(&text, "Leftovers:"), Some("3"));
    assert_eq!(
        below(&text, "Leftovers:"),
        ["41  cargo test", "42  sleep 60", "and 1 more"]
    );

    let status = worktree(&mut view);
    status.workspace.usage = Some(from(json!({"memory_bytes": 0, "processes": 2})));
    let text = shown(&view);
    let usage = field(&text, "Usage:").unwrap_or_default();
    assert!(usage.ends_with(", 2 processes"), "{text}");
}

#[test]
fn tokens_show_the_latest_turn_by_the_prompts_through_its_own() {
    let mut view = chat_view();
    assert_eq!(field(&shown(&view), "Tokens:"), Some("none"));

    view.status.tokens = Some(from(json!({
        "execution": "e1",
        "session": "s1",
        "number": 1,
        "model": "claude-opus-5-5",
        "responses": 1,
        "tokens": {"uncached": 3, "cache_read": 2_000, "cache_write_5m": 40,
            "cache_write_1h": 0, "output": 7, "reasoning": 0},
        "cache_hit": true,
        "context": 2_050,
    })));
    let text = shown(&view);
    assert_eq!(
        field(&text, "Tokens:"),
        Some("turn 1, claude-opus-5-5, 1 response"),
        "{text}"
    );
    assert_eq!(
        below(&text, "Tokens:"),
        [
            "3 uncached, 2.0k cache reads, 40 cache writes, 7 output",
            "2.0k context, cache hit on first request",
        ]
    );
}

#[test]
fn ci_jobs_show_their_subject_and_what_holds_waiting_ones() {
    let mut view = workspace_view();
    let text = shown(&view);
    assert_eq!(field(&text, "CI jobs:"), None);
    assert_eq!(field(&text, "Waiting jobs:"), None);

    let job = json!({
        "job": {"handle": "h", "id": 3, "labels": [], "name": "lint", "run": 9},
        "run": {"commit": "abc", "trigger": {"pull": {"number": 12}}, "url": "https://forge.example/team/repo/actions/runs/9"},
    });
    let mut running = test_support::workspace("job-1", "repo", "ci-lint", Path::new("/w"));
    running.name = from(json!("ci-lint"));
    running.job = Some(from(job.clone()));
    view.status.jobs = vec![running];
    view.status.waiting_jobs = from(json!([{
        "id": "q-1", "kind": "job", "name": "ci-test", "agent": "none", "state": "queued",
        "position": 1, "created_at": 0, "repository_id": null, "space_id": null,
        "job": job,
        "wait": {"state": "held", "held_by": {"reason": "memory", "needed": 3, "left": 1}},
    }]));
    let text = shown(&view);
    assert_eq!(field(&text, "CI jobs:"), Some("1"));
    let jobs = below(&text, "CI jobs:");
    assert!(
        jobs.len() == 1 && jobs[0].starts_with("ci-lint") && jobs[0].contains("lint"),
        "{text}"
    );
    assert_eq!(field(&text, "Waiting jobs:"), Some("1"));
    let waiting = below(&text, "Waiting jobs:");
    assert!(
        waiting.len() == 1 && waiting[0].starts_with("ci-test") && waiting[0].contains("held by"),
        "{text}"
    );
}

#[test]
fn sessions_and_transcripts_list_each_with_why_a_list_failed() {
    let mut view = workspace_view();
    view.sessions = from(json!([{"name": "fix-login", "agent": "claude", "clients": 1}]));
    view.transcripts = from(json!([
        {"agent": "claude", "session": "s-1", "current": true, "path": "/t/s-1.jsonl", "files": []},
        {"agent": "codex", "session": "s-2", "current": false, "error": "unreadable", "files": []},
        {"agent": "codex", "session": "s-3", "current": false, "files": []},
    ]));
    let text = shown(&view);
    assert_eq!(field(&text, "Sessions:"), Some("1"));
    let sessions = below(&text, "Sessions:");
    assert!(
        sessions.len() == 1 && sessions[0].starts_with("fix-login  claude"),
        "{text}"
    );
    assert_eq!(field(&text, "Transcripts:"), Some("3"));
    assert_eq!(
        below(&text, "Transcripts:"),
        [
            "claude  s-1  running  /t/s-1.jsonl",
            "codex  s-2  unreadable",
            "codex  s-3  not found",
        ]
    );

    view.sessions = Vec::new();
    view.sessions_error = Some("no terminal host".into());
    view.transcripts = Vec::new();
    view.transcripts_error = Some("daemon refused".into());
    let text = shown(&view);
    assert_eq!(field(&text, "Sessions:"), Some("0"));
    assert_eq!(below(&text, "Sessions:"), ["no terminal host"]);
    assert_eq!(field(&text, "Transcripts:"), Some("0"));
    assert_eq!(below(&text, "Transcripts:"), ["daemon refused"]);
}

#[test]
fn the_prompt_cache_shows_whether_it_expired() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Agent state:"), Some("none"));
    assert_eq!(field(&shown(&view), "Prompt cache:"), None);

    let idle = states::running(Some(crate::state::AgentState::Idle));
    worktree(&mut view).workspace.space_state = SpaceState::of(&idle);
    let later = NOW + Duration::from_secs(300);
    worktree(&mut view).workspace.agent_state = Some(from(json!({
        "state": "idle", "since": 0, "prompt_cache_expires_at": later,
    })));
    let expires = format!("expires at {}", later.local_minutes());
    assert_eq!(
        field(&shown(&view), "Prompt cache:"),
        Some(expires.as_str())
    );

    let earlier = NOW - Duration::from_secs(300);
    worktree(&mut view).workspace.agent_state = Some(from(json!({
        "state": "idle", "since": 0, "prompt_cache_expires_at": earlier,
    })));
    let expired = format!("expired at {}", earlier.local_minutes());
    assert_eq!(
        field(&shown(&view), "Prompt cache:"),
        Some(expired.as_str())
    );
}

#[test]
fn sleep_shows_how_long_and_when_its_timer_fires() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Sleep:"), None);

    worktree(&mut view).workspace.sleep = Some(crate::state::Sleep::Turn);
    assert_eq!(field(&shown(&view), "Sleep:"), Some("until the next turn"));

    worktree(&mut view).workspace.sleep = Some(crate::state::Sleep::Manual);
    assert_eq!(
        field(&shown(&view), "Sleep:"),
        Some("manual (shoal sleep s7 --undo)")
    );

    let timer = NOW + Duration::from_secs(1200);
    let workspace = &mut worktree(&mut view).workspace;
    workspace.sleep = None;
    workspace.wake_at = Some(timer);
    let awake = format!("awake; timer at {}", timer.local_minutes());
    assert_eq!(field(&shown(&view), "Sleep:"), Some(awake.as_str()));

    worktree(&mut view).workspace.sleep = Some(crate::state::Sleep::Permanent);
    let permanent = format!("permanent; timer at {}", timer.local_minutes());
    assert_eq!(field(&shown(&view), "Sleep:"), Some(permanent.as_str()));
}

#[test]
fn an_asleep_agent_shows_how_to_wake_it_and_what_it_keeps() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Asleep:"), None);

    let until = NOW + Duration::from_secs(3600);
    let asleep: crate::model::Asleep = from(json!({
        "cause": {"kind": "idle_sleep"}, "between_turns": true,
        "keeps": [{"kind": "simulator", "until": until}, {"kind": "containers", "name": "db"}],
    }));
    let mut snapshot = states::stopped();
    snapshot.agent.asleep = Some(asleep.clone());
    let workspace = &mut worktree(&mut view).workspace;
    workspace.space_state = SpaceState::of(&snapshot);
    workspace.asleep = Some(asleep);
    let text = shown(&view);
    let asleep = field(&text, "Asleep:").unwrap_or_default();
    assert!(
        asleep.contains("an update arrives for it") && asleep.contains("shoal attach s7"),
        "{text}"
    );
    let keeps = field(&text, "Keeps:").unwrap_or_default();
    let simulator = format!("(until {})", until.local_minutes());
    assert!(
        keeps.contains(&simulator) && keeps.ends_with(" db"),
        "{text}"
    );
}

#[test]
fn a_restart_shows_whether_it_is_in_place_and_its_permission_change() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Restart:"), None);

    worktree(&mut view).workspace.restart = Some(from(json!({"wait": true})));
    let text = shown(&view);
    let restart = field(&text, "Restart:").unwrap_or_default();
    assert!(!restart.contains(", "), "{text}");

    worktree(&mut view).workspace.restart = Some(from(json!({
        "wait": true, "in_place": true, "change": {"set": {"push": "deny"}, "dropped": ["merge"]},
    })));
    let text = shown(&view);
    let restart = field(&text, "Restart:").unwrap_or_default();
    assert!(
        restart.contains(", in place, with ") && restart.contains("push=deny"),
        "{text}"
    );
}

#[test]
fn retries_show_the_next_attempt_or_that_the_agent_was_asked_to_continue() {
    let mut view = workspace_view();
    let text = shown(&view);
    assert_eq!(field(&text, "API retry:"), None);
    assert_eq!(field(&text, "Turn retry:"), None);

    let next = NOW + Duration::from_secs(42);
    view.status.proxy_retry = Some(from(json!({
        "failure": "rate_limited", "attempt": 2, "next_at": next,
    })));
    let due = NOW + Duration::from_secs(600);
    view.status.turn_retry = Some(from(json!({
        "failure": "overloaded", "attempt": 3, "delivered": false, "due_at": due,
    })));
    let text = shown(&view);
    let api = field(&text, "API retry:").unwrap_or_default();
    assert!(
        api.contains("(attempt 2 failed)") && api.ends_with("next attempt in 42s"),
        "{text}"
    );
    let turn = field(&text, "Turn retry:").unwrap_or_default();
    let at = format!("(attempt 3) at {}", due.local_minutes());
    assert!(turn.ends_with(&at), "{text}");

    view.status.turn_retry = Some(from(json!({
        "failure": "overloaded", "attempt": 3, "delivered": true, "due_at": due,
    })));
    let text = shown(&view);
    let turn = field(&text, "Turn retry:").unwrap_or_default();
    assert!(turn.ends_with("agent asked to continue"), "{text}");
}

#[test]
fn progress_shows_its_summary_and_status_line() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Progress:"), Some("none"));

    worktree(&mut view).workspace.progress = Some(from(json!({
        "status": "Reproduced the bug", "updated_at": 0,
        "steps": [{"name": "Reproduce", "done": true}, {"name": "Fix", "done": false}],
    })));
    let text = shown(&view);
    let summary = field(&text, "Progress:").unwrap_or_default();
    assert!(summary.starts_with("1/2"), "{text}");
    let lines = below(&text, "Progress:");
    assert_eq!(lines.first(), Some(&"Reproduced the bug"), "{text}");
}

#[test]
fn leases_show_ports_simulators_containers_and_resources() {
    let mut view = workspace_view();
    let text = shown(&view);
    assert_eq!(field(&text, "Ports:"), Some("0"));
    assert_eq!(field(&text, "Simulators:"), Some("0"));
    assert_eq!(field(&text, "Containers:"), None);
    assert_eq!(field(&text, "Resources:"), Some("0"));

    let status = worktree(&mut view);
    status.ports = from(json!([{
        "workspace_id": "ws-7", "name": "web", "port": 4100, "env_var": "WEB_PORT", "reason": null,
    }]));
    status.simulators = from(json!([
        {
            "id": "sim-1", "lease_name": null, "udid": null, "state": "creating",
            "device": "iPhone 17", "runtime": "iOS 26", "acquirer": {"kind": "user"},
            "workspace_id": "ws-7", "installed_apps": 0, "last_used": 0,
        },
        {
            "id": "sim-2", "lease_name": "ipad", "udid": "UDID-2", "state": "leased",
            "device": "iPad Air", "runtime": "iOS 26", "acquirer": {"kind": "user"},
            "workspace_id": "ws-7", "installed_apps": 0, "last_used": 0,
        },
    ]));
    status.containers = Some(from(json!({
        "workspace_id": "ws-7", "project": "shoal-ws-7", "compose": "compose.yml",
        "runtime": "docker", "state": "running", "acquirer": {"kind": "user"},
    })));
    status.resources = from(json!([{
        "id": "r-1", "pool": "devices", "name": "lease", "resource": "pixel", "mode": "write",
        "scope": "global", "acquirer": {"kind": "user"}, "workspace_id": "ws-7", "created_at": 0,
    }]));
    let text = shown(&view);
    assert_eq!(field(&text, "Ports:"), Some("1"));
    assert_eq!(below(&text, "Ports:"), ["web=4100 (WEB_PORT)"]);
    assert_eq!(field(&text, "Simulators:"), Some("2"));
    let simulators = below(&text, "Simulators:");
    assert!(
        simulators.len() == 2
            && simulators[0].starts_with("default=pending")
            && simulators[0].ends_with("iPhone 17  iOS 26")
            && simulators[1].starts_with("ipad=UDID-2"),
        "{text}"
    );
    let containers = field(&text, "Containers:").unwrap_or_default();
    assert!(
        containers.starts_with("shoal-ws-7  running  acquired by "),
        "{text}"
    );
    assert_eq!(field(&text, "Resources:"), Some("1"));
    let resources = below(&text, "Resources:");
    assert!(
        resources.len() == 1 && resources[0].starts_with("devices/lease -> pixel [write]"),
        "{text}"
    );
}

#[test]
fn issues_show_their_state_errors_and_other_workers() {
    let mut view = workspace_view();
    let first = "https://forge.example/team/repo/issues/12";
    let second = "https://forge.example/team/repo/issues/13";
    view.status.issues = from(json!([
        {
            "url": first, "error": null,
            "workers": [{"id": "w", "name": "Other fix", "number": 27}],
        },
        {"url": second, "error": "not assigned on the forge"},
    ]));
    view.status.issue_states = from(json!([
        {"url": first, "state": "open"},
        {"url": second, "state": null, "error": "the forge did not answer"},
    ]));
    let text = shown(&view);
    assert_eq!(fields(&text, "Issue:"), [first, second]);
    let issue = below(&text, "Issue:");
    assert!(
        issue.len() == 2 && issue[0] == "State:       open" && issue[1].contains("Other fix"),
        "{text}"
    );
    assert_eq!(
        below_line(&text, |line| line.ends_with(second)),
        ["not assigned on the forge", "the forge did not answer"],
        "{text}"
    );
}

#[test]
fn completion_shows_its_cleanup_summary_results_and_error() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "Completion:"), None);

    let mut completion = test_support::completion();
    view.status.completion = Some(completion.clone());
    assert_eq!(
        field(&shown(&view), "Completion:"),
        Some("done (cleanup requested)")
    );

    completion.cleanup = false;
    completion.integrated = true;
    completion.summary = Some("Found the cause".into());
    completion.results =
        from(json!([{"id": 1, "name": "report.md"}, {"id": 2, "name": "log.txt"}]));
    completion.error = Some("cleanup failed".into());
    view.status.completion = Some(completion);
    let text = shown(&view);
    assert_eq!(
        field(&text, "Completion:"),
        Some("done (no cleanup requested, integrated elsewhere)")
    );
    assert_eq!(
        below(&text, "Completion:"),
        [
            "Summary:     Found the cause",
            "Results:     report.md, log.txt",
            "cleanup failed",
        ]
    );
}

#[test]
fn a_watched_pr_shows_its_state_review_checks_and_errors() {
    let mut view = workspace_view();
    let url = "https://forge.example/team/repo/pulls/14";
    view.status.pr_cleanup = Some(from(json!({"urls": [url], "head": null})));
    view.status.prs = from(json!([{
        "url": url, "state": "open", "merge_conflicts": true, "review": "approved",
        "checks": [{"name": "test", "result": "success"}, {"name": "lint", "result": "failure"}],
        "waiting_runs": [{"url": "https://forge.example/team/repo/actions/runs/1"}],
        "errors": ["reviews lookup failed"],
    }]));
    let text = shown(&view);
    assert_eq!(field(&text, "PR watch:"), Some(url));
    let pr = below(&text, "PR watch:");
    assert_eq!(pr.len(), 7, "{text}");
    assert_eq!(pr[0], "State:       open, merge conflicts");
    assert_eq!(pr[1], "Review:      approved");
    assert_eq!(pr[2], "Checks:      2");
    assert_eq!(pr[3..5], ["test: success", "lint: failure"]);
    assert!(pr[5].starts_with("1 CI run waits"), "{text}");
    assert_eq!(pr[6], "reviews lookup failed");
}

#[test]
fn a_pr_without_a_state_shows_no_checks_count() {
    let mut view = workspace_view();
    let url = "https://forge.example/team/repo/pulls/14";
    view.status.pr_cleanup = Some(from(json!({"urls": [url], "head": null})));
    view.status.prs = from(json!([{
        "url": url, "state": null, "merge_conflicts": false, "review": null, "checks": [],
    }]));
    let text = shown(&view);
    assert_eq!(below(&text, "PR watch:"), Vec::<&str>::new());

    view.status.prs = from(json!([{
        "url": url, "state": "open", "merge_conflicts": false, "review": null, "checks": [],
    }]));
    let text = shown(&view);
    assert_eq!(
        below(&text, "PR watch:"),
        ["State:       open, no merge conflicts", "Checks:      0"]
    );
}

#[test]
fn pr_watch_shows_none_or_an_acknowledged_head_and_its_error() {
    let mut view = workspace_view();
    assert_eq!(field(&shown(&view), "PR watch:"), Some("none"));

    let head = "0123456789abcdef0123456789abcdef01234567";
    view.status.pr_cleanup = Some(from(json!({"head": head, "error": "lookup failed"})));
    let text = shown(&view);
    assert_eq!(field(&text, "PR watch:"), Some(head));
    assert_eq!(below(&text, "PR watch:"), ["lookup failed"]);
}

#[test]
fn opened_and_related_items_show_their_titles() {
    let mut view = workspace_view();
    let opened = "https://forge.example/team/repo/issues/20";
    let related = "https://forge.example/team/repo/pulls/21";
    worktree(&mut view).workspace.links = from(json!({
        "issues": [], "prs": [],
        "opened": [{"kind": "issue", "url": opened, "title": "Flaky test"}],
        "related": [{"kind": "pr", "url": related}],
    }));
    let text = shown(&view);
    let opened_line = format!("{opened} Flaky test");
    assert_eq!(fields(&text, "Opened:"), [opened_line.as_str()]);
    assert_eq!(fields(&text, "Related:"), [related]);
}

#[test]
fn permissions_list_each_value_with_its_source_or_say_why_they_are_unavailable() {
    let mut view = workspace_view();
    view.status.permissions_error = Some("config is invalid".into());
    let text = shown(&view);
    assert_eq!(field(&text, "Permissions:"), Some("unavailable"));
    assert_eq!(below(&text, "Permissions:"), ["config is invalid"]);

    let permissions = Permissions::of_mode(PermissionsConfig::KEY_DEFAULTS);
    let (value, from) = permissions.get(PermissionKey::Push);
    view.status.permissions = Some(permissions);
    let text = shown(&view);
    let lines = below(&text, "Permissions:");
    assert_eq!(lines.len(), PermissionKey::ALL.len(), "{text}");
    let push = lines.iter().find(|line| line.starts_with("push "));
    let words = push.map(|line| line.split_whitespace().collect::<Vec<_>>());
    let from = from.to_string();
    assert_eq!(words, Some(vec!["push", value, from.as_str()]), "{text}");
}

#[test]
fn cleanup_shows_its_reason_grace_period_and_error() {
    let mut view = workspace_view();
    let text = shown(&view);
    let reason = CleanupReason::AgentRunning.to_string();
    assert_eq!(field(&text, "Cleanup:"), Some(reason.as_str()));
    assert_eq!(field(&text, "Grace period:"), None);
    assert_eq!(field(&text, "Auto cleanup:"), None);

    let at = NOW + Duration::from_secs(900);
    view.status.cleanup_at = Some(at);
    worktree(&mut view).cleanup_error = Some("worktree is locked".into());
    let text = shown(&view);
    let ends = format!("ends {}", at.local_minutes());
    assert_eq!(field(&text, "Grace period:"), Some(ends.as_str()));
    assert_eq!(field(&text, "Auto cleanup:"), Some("worktree is locked"));
}

#[test]
fn attention_counts_what_waits_for_the_user() {
    let mut view = workspace_view();
    view.status.attention = Attention {
        unread_notifications: 4,
        waiting_threads: 1,
        pending_approvals: 2,
        attached_files: 3,
    };
    let text = shown(&view);
    assert_eq!(field(&text, "Review:"), Some("none"));
    assert_eq!(field(&text, "Threads:"), Some("1 waiting"));
    assert_eq!(field(&text, "Approvals:"), Some("2 pending"));
    assert_eq!(field(&text, "Files:"), Some("3 attached"));
    assert_eq!(field(&text, "Notifications:"), Some("4 unread"));

    let url = "https://forge.example/team/repo/pulls/14";
    worktree(&mut view).workspace.review =
        from(json!([{"kind": "pr", "url": url, "created_at": 0}]));
    let text = shown(&view);
    assert_eq!(field(&text, "Review:"), Some("ready for review"));
    assert!(text.contains(url), "{text}");
}

#[test]
fn a_space_on_another_machine_names_the_machine() {
    let mut view = chat_view();
    let text = shown(&view);
    assert!(!text.contains("Runs on machine"), "{text}");

    view.status.machine = Some(from(json!({"id": "m-1", "name": "laptop"})));
    let text = shown(&view);
    let last = text.lines().last().unwrap_or_default();
    assert!(last.starts_with("Runs on machine laptop"), "{text}");
}

fn view_of(space: &Space) -> StatusView {
    match space.clone().into_workspace() {
        Ok(workspace) => {
            let mut view = workspace_view();
            worktree(&mut view).workspace = workspace;
            view
        }
        Err(chat) => view(SpaceDetail::Chat {
            chat: Box::new(chat),
        }),
    }
}

#[test]
fn status_shows_each_state() {
    let shown: Vec<String> = (test_support::states::samples().iter())
        .map(|sample| {
            let text = shown(&view_of(&sample.space));
            let lines =
                text.lines().take(1).chain((text.lines()).filter(|line| {
                    line.starts_with("Agent state:") || line.starts_with("Asleep:")
                }));
            lines.collect::<Vec<_>>().join(" | ")
        })
        .collect();
    assert_eq!(
        shown,
        [
            "preparing  preparing | Agent state:   none",
            "failed setup  failed | Agent state:   none",
            "removing  removing | Agent state:   none",
            "working  ready | Agent state:   working",
            "needs input  ready | Agent state:   needs input",
            "waiting  ready | Agent state:   waiting",
            "idle asleep  ready | Agent state:   waiting",
            "stopped asleep  ready | Agent state:   none | Asleep:        idle while the user is away; wakes once an update arrives for it; wake it now with shoal attach s8 or shoal queue start s8",
            "ready  ready | Agent state:   waiting",
            "blocked  ready | Agent state:   waiting",
            "finished  ready | Agent state:   waiting",
            "stopped  ready | Agent state:   none",
            "stopped done  ready | Agent state:   none",
            "process running  ready | Agent state:   none",
            "unconfirmed  ready | Agent state:   none",
            "parent working  ready | Agent state:   none",
            "parent idle  ready | Agent state:   none",
            "inactive  ready | Agent state:   none",
            "queued  ready | Agent state:   none",
            "starting  ready | Agent state:   none",
            "chat working  working | Agent state:   working",
            "chat ready  ready | Agent state:   waiting",
            "chat done  finished | Agent state:   waiting",
            "chat needs input  needs input | Agent state:   needs input",
            "chat stopped  stopped",
            "chat finished  finished",
            "chat blocked  blocked",
            "chat asleep  asleep | Asleep:        idle while the user is away; wakes once an update arrives for it; wake it now with shoal attach s28 or shoal queue start s28",
        ]
    );
}

#[test]
fn status_names_each_cleanup_reason() {
    let reasons = [
        CleanupReason::NotReady {
            state: crate::state::WorkspaceState::Preparing,
        },
        CleanupReason::Held,
        CleanupReason::WaitingThread,
        CleanupReason::PrProposal,
        CleanupReason::PushRequest,
        CleanupReason::Converting,
        CleanupReason::MergeRuns,
        CleanupReason::QueuedAgent,
        CleanupReason::AgentRunning,
        CleanupReason::Recovering,
        CleanupReason::AwaitsResume,
        CleanupReason::AncestorCompleted {
            workspace: "parent".into(),
        },
        CleanupReason::PrWatch,
        CleanupReason::Completed { integrated: false },
        CleanupReason::Completed { integrated: true },
        CleanupReason::Issue,
        CleanupReason::ParentAgentRunning,
        CleanupReason::SpacesBelow,
        CleanupReason::RunningCommands,
        CleanupReason::Permits,
        CleanupReason::Simulators,
        CleanupReason::Containers,
        CleanupReason::MissingDirectory,
        CleanupReason::Dirty,
        CleanupReason::Unpushed { commits: 2 },
        CleanupReason::DirectoryProcesses {
            processes: vec!["cargo".into()],
        },
        CleanupReason::IdleDisabled,
        CleanupReason::InspectionFailed {
            error: "git failed".into(),
        },
        CleanupReason::Idle { minutes: 30 },
    ];
    let shown: Vec<String> = (reasons.into_iter())
        .map(|reason| {
            let mut view = workspace_view();
            view.status.cleanup_reason = reason;
            field(&shown(&view), "Cleanup:").unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        shown,
        [
            "Workspace state: preparing",
            "Kept by holds",
            "Thread waiting for its holder",
            "PR proposal waiting for approval",
            "Push waiting for approval",
            "Agent restarting after a conversion",
            "Waiting for CI runs of the merge",
            "Queued agent",
            "Agent running",
            "Execution recovery pending",
            "Stopped work waits for shoal resume",
            "parent done; completion cleanup pending",
            "Waiting for watched PRs to merge",
            "Done; completion cleanup pending",
            "Done; integrated elsewhere",
            "Assigned issue",
            "Parent agent running",
            "Spaces below",
            "Tracked commands running",
            "Resource permits held",
            "Simulator leases held",
            "Containers not stopped",
            "Directory missing",
            "Uncommitted or untracked changes",
            "2 commits neither pushed nor on the local default branch",
            "Processes using the directory: cargo",
            "Idle cleanup disabled",
            "Inspection failed: git failed",
            "Removed after 30 idle minutes",
        ]
    );
}

#[test]
fn a_queued_agent_shows_its_place_and_what_it_waits_for() {
    for mut view in [workspace_view(), chat_view()] {
        view.status.queued_agent = Some(from(json!({
            "id": "e1", "kind": "launch", "repository_id": "r", "name": "ui",
            "agent": "claude", "issue_title": null, "state": "queued", "position": 3,
            "created_at": 0, "space_id": null,
            "wait": {"state": "held", "held_by": {"reason": "max_heavy_agents"}},
        })));
        let text = shown(&view);
        assert_eq!(
            field(&text, "Agent queue:"),
            Some("queued, position 3, held by machine.max_heavy_agents"),
            "{text}"
        );
    }
}
