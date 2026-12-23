use serde_json::json;
use shoal_protocol::{
    model::{ItemRole, RunningBuild, Workspace},
    state::WorkspaceState,
};

use super::*;

#[test]
fn a_workspace_whose_agent_waits_in_the_queue_reports_queued() {
    let workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        "/work".into(),
        shoal_protocol::model::Head::Branch("work".into()),
        WorkspaceState::Ready,
    );
    let entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "entry", "kind": "launch", "repository_id": "repo", "name": "work",
        "agent": "claude", "state": "queued", "position": 1, "created_at": 0,
        "space_id": workspace.id,
    }))
    .unwrap();
    let facts = SpaceFacts {
        queued: vec![entry],
        ..facts(Space::from(workspace))
    };
    let summary = summary(facts, None, "laptop");
    assert_eq!(summary.parent, SpaceId::root());
    assert_eq!(summary.status, ListStatus::Queued);
}

#[test]
fn a_task_space_reports_its_queued_seed_build_until_the_build_runs() {
    let mut task =
        shoal_protocol::test_support::chat("task", Some("repo"), "chat", "/repo".as_ref());
    (task.hidden, task.instead.task) = (true, Some(shoal_protocol::model::SpaceTask::SeedBuild));
    let entry: QueueEntry = serde_json::from_value(serde_json::json!({
        "id": "seed", "kind": "seed_build", "repository_id": "repo", "name": "seed build",
        "agent": "", "state": "queued", "position": 1, "created_at": 0, "space_id": "task",
    }))
    .unwrap();
    let build: RunningBuild = serde_json::from_value(serde_json::json!({
        "kind": "seed_build", "repository_id": "repo", "space_id": "task", "name": "seed build",
        "reservation": {"holds": 0, "reserves": 0},
    }))
    .unwrap();
    let status = |builds: Vec<RunningBuild>| {
        let facts = SpaceFacts {
            parent: SpaceId::system(),
            queued: vec![entry.clone()],
            builds,
            ..facts(task.clone())
        };
        summary(facts, None, "laptop").status
    };

    assert_eq!(status(Vec::new()), ListStatus::Queued);
    assert_eq!(status(vec![build]), ListStatus::ProcessRunning);
}

fn facts(space: Space) -> SpaceFacts {
    SpaceFacts {
        space,
        parent: SpaceId::root(),
        saved: false,
        threads: Vec::new(),
        approvals: Vec::new(),
        running: None,
        stoppable: false,
        works: false,
        awaits_activity: false,
        own_agent: false,
        agent: false,
        queued: Vec::new(),
        builds: Vec::new(),
        unfinished: None,
        priority: None,
    }
}

#[test]
fn a_space_reports_its_parent_on_another_machine_and_its_agent() {
    let workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        "/work".into(),
        shoal_protocol::model::Head::Branch("work".into()),
        WorkspaceState::Ready,
    );
    let elsewhere = SpaceId::from("coordinator-elsewhere".to_owned());
    let facts = SpaceFacts {
        parent: elsewhere.clone(),
        agent: true,
        ..facts(Space::from(workspace))
    };
    let summary = summary(facts, None, "laptop");
    assert_eq!(summary.parent, elsewhere);
    assert!(summary.agent);
}

fn workspace(name: &str, done: bool) -> Workspace {
    let mut workspace = Workspace::new_record(
        "repo".into(),
        name.into(),
        format!("/{name}").into(),
        shoal_protocol::model::Head::Branch(name.into()),
        WorkspaceState::Ready,
    );
    if done {
        shoal_protocol::test_support::finish(&mut workspace);
    }
    workspace
}

fn failed_launch(space: &SpaceId) -> QueueEntry {
    serde_json::from_value(json!({
        "id": format!("{space}-launch"), "kind": "launch", "repository_id": "repo",
        "name": "work", "agent": "claude", "state": "failed", "created_at": 0,
        "space_id": space,
    }))
    .unwrap()
}

fn links() -> shoal_protocol::model::SpaceLinks {
    let url = |path: &str| format!("https://forge.example/team/repo/{path}");
    serde_json::from_value(json!({
        "issues": [{"kind": "issue", "url": url("issues/1")}],
        "prs": [{"kind": "pr", "url": url("pulls/2")}],
        "opened": [
            {"kind": "issue", "url": url("issues/3")},
            {"kind": "ci", "url": url("actions/runs/5")},
        ],
        "related": [{"kind": "issue", "url": url("issues/4")}],
    }))
    .unwrap()
}

#[test]
fn a_done_space_reports_its_assigned_and_opened_issues_and_prs_but_works_none() {
    let mut done = workspace("done", true);
    done.links = links();
    let summary = summary(facts(Space::from(done)), None, "laptop");
    let items: Vec<(String, ItemRole)> = (summary.items.iter())
        .map(|item| (item.url.to_string(), item.role))
        .collect();
    let url = |path: &str| format!("https://forge.example/team/repo/{path}");
    assert_eq!(
        items,
        [
            (url("issues/1"), ItemRole::Assigned),
            (url("pulls/2"), ItemRole::Assigned),
            (url("issues/3"), ItemRole::Opened),
        ]
    );
    assert_eq!(summary.worked_issues().count(), 0);
    assert_eq!(summary.assigned_prs().count(), 1);
}

#[test]
fn only_an_unfinished_plan_reports_a_planning_reservation() {
    for (mode, done, reserves) in [
        ("plan", false, true),
        ("plan", true, false),
        ("chat", false, false),
    ] {
        let mut space = workspace("planner", done);
        space.mode = Some(mode.into());
        space.links = links();
        let issue = space.links.related[0].url.clone();
        space.links.subject = Some(issue.clone());
        let reported = summary(facts(Space::from(space)), None, "laptop");
        assert_eq!(
            reported.planning,
            reserves.then_some(issue),
            "{mode}, done={done}"
        );
    }
}

#[test]
fn an_open_space_works_only_its_assigned_issues() {
    let mut open = workspace("open", false);
    open.links = links();
    let summary = summary(facts(Space::from(open)), None, "laptop");
    let worked: Vec<String> = summary.worked_issues().map(ToString::to_string).collect();
    assert_eq!(worked, ["https://forge.example/team/repo/issues/1"]);
}

#[test]
fn a_space_reports_saved_work_before_a_failed_launch_unless_its_assignment_is_done() {
    let resumable = |name: &str, done: bool, saved: bool, failed: bool| {
        let workspace = workspace(name, done);
        let queued = failed.then(|| failed_launch(&workspace.id));
        let facts = SpaceFacts {
            saved,
            queued: queued.into_iter().collect(),
            ..facts(Space::from(workspace))
        };
        summary(facts, None, "laptop").resumable
    };
    assert_eq!(
        resumable("saved", false, true, true),
        Some(Resumable::Saved)
    );
    assert_eq!(resumable("done", true, true, false), Some(Resumable::Done));
    assert_eq!(
        resumable("failed", false, false, true),
        Some(Resumable::FailedLaunch)
    );
    assert_eq!(
        resumable("done-and-failed", true, true, true),
        Some(Resumable::FailedLaunch)
    );
    assert_eq!(resumable("nothing", false, false, false), None);
}

#[tokio::test(start_paused = true)]
async fn a_changed_origin_reaches_reports_once_the_read_one_goes_stale() {
    let mut repository = Repository {
        id: "repo".into(),
        number: 1.into(),
        path: "/repo".into(),
        source: "https://forge.example/me/old.git".into(),
        last_used: 0,
        name: Some("app".into()),
        workspaces_dir: "/shoal/app".into(),
        contribution: false,
        shared_url: None,
        origin: None,
    };
    let mut origins = Origins::default();
    let first = origins.of(&repository).await.origin;
    repository.source = "https://forge.example/me/new.git".into();
    assert_eq!(origins.of(&repository).await.origin, first);
    tokio::time::advance(ORIGIN_FRESH).await;
    assert_ne!(origins.of(&repository).await.origin, first);
}

#[test]
fn a_space_reports_each_thread_it_numbers_by_its_own_number() {
    let thread: Thread = serde_json::from_value(json!({
        "id": 1, "space_number": 1, "item": 1, "space_id": "cache", "space": "cache",
        "kind": "question", "name": "Which database?", "opener": "user",
        "holder": {"kind": "space", "id": "cache"}, "created_at": 0, "posts": [],
        "numbers": [
            {"space_id": "cache", "space_number": 1, "item": 1},
            {"space_id": "api", "space_number": 2, "item": 4},
        ],
    }))
    .unwrap();
    let numbers = |space: &str| -> Vec<String> {
        let space = SpaceId::from(space.to_owned());
        (numbered_by(vec![thread.clone()], &space, "laptop").iter())
            .map(|thread| thread.number.thread().to_string())
            .collect()
    };
    assert_eq!(numbers("cache"), ["s1/t1"]);
    assert_eq!(numbers("api"), ["s2/t4"]);
    assert!(numbers("docs").is_empty());
}

#[test]
fn a_space_reports_the_priority_set_on_it() {
    let space = shoal_protocol::test_support::chat("chat", Some("repo"), "chat", "/repo".as_ref());
    let urgent = shoal_protocol::priority::Priority::URGENT;
    let facts = SpaceFacts {
        priority: Some(urgent),
        ..facts(space)
    };
    assert_eq!(summary(facts, None, "laptop").priority, Some(urgent));
}
