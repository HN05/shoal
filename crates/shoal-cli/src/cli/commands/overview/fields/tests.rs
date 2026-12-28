use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;

const NOW: UnixTime = UnixTime::from_seconds(1_800_000_000);

fn from<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn worktree() -> WorktreeFields {
    WorktreeFields {
        path: "/work/fix-login".into(),
        head: Head::Branch("fix-login".into()),
        copied_from: None,
        base_worktree: None,
        stacked_worktrees: Vec::new(),
        readers: Vec::new(),
        setup: Setup::Finished,
        job: None,
        sync: None,
        error: None,
    }
}

fn space(worktree: Option<WorktreeFields>) -> SpaceFields {
    SpaceFields {
        parent: None,
        reads: Vec::new(),
        disposable: false,
        worktree: worktree.map(Box::new),
        conversion: None,
        running_units: Vec::new(),
    }
}

fn shown(fields: &SpaceFields) -> Vec<(String, String)> {
    rows(fields, Palette::stdout(true), NOW)
}

fn field(fields: &SpaceFields, name: &str) -> Option<String> {
    (shown(fields).into_iter()).find_map(|(field, text)| (field == name).then_some(text))
}

#[test]
fn a_workspace_shows_its_path_branch_and_setup() {
    let shown = shown(&space(Some(worktree())));
    let names: Vec<&str> = shown.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["path", "branch", "setup"]);
    assert_eq!(shown[0].1, "/work/fix-login");
    assert_eq!(shown[1].1, "fix-login");
}

#[test]
fn a_workspace_at_a_commit_shows_the_commit_instead_of_a_branch() {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let fields = space(Some(WorktreeFields {
        head: from(json!({"at": {"commit": commit}})),
        ..worktree()
    }));
    assert_eq!(field(&fields, "branch"), None);
    assert_eq!(field(&fields, "at").as_deref(), Some("0123456"));
}

#[test]
fn a_copy_names_its_source_and_checkpoint() {
    let copied = |copied: Value| {
        let fields = space(Some(WorktreeFields {
            copied_from: Some(from(copied)),
            ..worktree()
        }));
        field(&fields, "copied from")
    };
    assert_eq!(
        copied(json!({
            "workspace": {"id": "ws-3", "name": "api", "branch": "api-part"},
            "checkpoint": 2, "commit": "abc", "head": "abc", "index": "idx",
            "starting_checkpoint": 1,
        }))
        .as_deref(),
        Some("api (api-part) (checkpoint 2)")
    );
    assert_eq!(
        copied(json!({
            "workspace": null, "commit": "abc", "head": "abc", "index": "idx",
            "starting_checkpoint": 1,
        }))
        .as_deref(),
        Some("a removed workspace")
    );
}

#[test]
fn setup_shows_whether_it_was_skipped_finished_or_waits() {
    let setup = |setup| {
        let fields = space(Some(WorktreeFields {
            setup,
            ..worktree()
        }));
        field(&fields, "setup").unwrap_or_default()
    };
    assert_eq!(setup(Setup::Finished), "finished");
    assert_eq!(setup(Setup::Running), "in progress");
    assert_eq!(setup(Setup::Skipped), "skipped");
    let waits = from(json!({"for": "blockers", "blocked_by": ["#12"]}));
    assert_eq!(setup(Setup::Waiting { waits }), "waiting for #12");
}

#[test]
fn sync_shows_when_it_last_synced_and_the_first_line_of_its_failure() {
    let sync = |sync: Value| {
        let fields = space(Some(WorktreeFields {
            sync: Some(from(sync)),
            ..worktree()
        }));
        field(&fields, "last sync").unwrap_or_default()
    };
    assert_eq!(sync(json!({"repository_id": "repo"})), "none");
    let synced = NOW - Duration::from_secs(600);
    let failing = NOW - Duration::from_secs(60);
    let text = sync(json!({
        "repository_id": "repo", "synced_at": synced, "failing_since": failing,
        "error": "fetch failed\nremote: try again",
    }));
    let expected = format!(
        "{}; failing since {}: fetch failed",
        synced.local_ago(NOW),
        failing.local_ago(NOW)
    );
    assert_eq!(text, expected);
}

#[test]
fn a_ci_job_workspace_shows_its_job_run_and_error() {
    let run = "https://forge.example/team/repo/actions/runs/2765";
    let mut fields = space(Some(WorktreeFields {
        error: Some("runner went away".into()),
        job: Some(from(json!({
            "job": {"handle": "h", "id": 3, "labels": [], "name": "test", "run": 2765},
            "run": {"commit": "abc", "trigger": {"pull": {"number": 12}}, "url": run},
        }))),
        ..worktree()
    }));
    fields.disposable = true;
    let job = field(&fields, "job").unwrap_or_default();
    assert!(job.contains("test") && job.contains("pr12"), "{job}");
    assert_eq!(field(&fields, "run").as_deref(), Some(run));
    assert_eq!(field(&fields, "error").as_deref(), Some("runner went away"));
    assert_eq!(field(&fields, "disposable").as_deref(), Some("yes"));
}

#[test]
fn a_workspace_names_the_spaces_and_worktrees_around_it() {
    let mut fields = space(Some(WorktreeFields {
        base_worktree: Some(from(json!({
            "id": "b", "number": 2, "path": "/work/api", "branch": "api",
            "writers": [{"id": "b", "number": 12, "name": "api"}],
        }))),
        stacked_worktrees: from(json!([
            {"id": "s", "number": 5, "path": "/work/ui", "branch": "ui-part",
                "writers": [{"id": "s", "number": 14, "name": "ui"}]},
            {"id": "t", "number": 6, "path": "/work/tidy"},
        ])),
        readers: from(json!([{"id": "h1", "name": "Ask"}, {"id": "h2", "name": "Read"}])),
        ..worktree()
    }));
    fields.parent = Some(from(json!({"id": "p", "name": "Plan"})));
    fields.reads = from(json!([
        {"worktree": {"id": "d", "number": 2, "path": "/work/docs"}, "access": "read",
            "writers": [{"id": "d", "number": 4, "name": "docs"}]},
    ]));
    assert_eq!(
        field(&fields, "base").as_deref(),
        Some("2 on api, written by s12 api")
    );
    assert_eq!(
        field(&fields, "stacked").as_deref(),
        Some("5 on ui-part, written by s14 ui; 6")
    );
    assert_eq!(field(&fields, "readers").as_deref(), Some("Ask, Read"));
    assert_eq!(field(&fields, "parent").as_deref(), Some("Plan (chat)"));
    assert_eq!(field(&fields, "reads").as_deref(), Some("docs"));
}

#[test]
fn a_chat_shows_only_the_fields_it_records() {
    let mut fields = space(None);
    assert!(shown(&fields).is_empty());
    fields.disposable = true;
    assert_eq!(
        shown(&fields),
        [("disposable".to_owned(), "yes".to_owned())]
    );
}

#[test]
fn a_conversion_shows_what_it_waits_for_and_whether_its_agent_stays_stopped() {
    let converts = |conversion: Value| {
        let fields = SpaceFields {
            conversion: Some(from(conversion)),
            ..space(None)
        };
        field(&fields, "converts").unwrap_or_default()
    };
    assert_eq!(
        converts(
            json!({"operation": 4, "kind": "to_agent", "step": "awaiting_turn", "waits": "turn"})
        ),
        "to another agent, waits for the agent's turn to end"
    );
    assert_eq!(
        converts(
            json!({"operation": 4, "kind": "to_workspace", "step": "preparing", "waits": "repair", "held": true})
        ),
        "into a workspace, waits for shoal setup to repair its setup, and its agent stays stopped"
    );
    assert_eq!(
        converts(json!({"operation": 4, "kind": "to_chat", "step": "handing_over"})),
        "into a chat, under way"
    );
}

#[test]
fn work_that_runs_names_what_holds_it_up() {
    let started = NOW - Duration::from_secs(120);
    let fields = SpaceFields {
        running_units: vec![from(json!({
            "kind": "request", "subject": "stop", "started": started,
            "waits": {
                "since": started, "gate": "agent_handover",
                "held_by": [{"kind": "pass", "subject": "conversion"}],
            },
        }))],
        ..space(None)
    };
    let expected = format!(
        "request stop since {}, waiting for agent_handover, held by pass conversion",
        started.local_ago(NOW)
    );
    assert_eq!(field(&fields, "runs"), Some(expected));
}
