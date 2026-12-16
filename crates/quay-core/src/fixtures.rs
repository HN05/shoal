use std::path::Path;

use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    alerts::Alert,
    approvals::ApprovalRequest,
    demos::Running,
    launches::settling::ModeOption,
    model::Repository,
    removal::UnsavedWork,
    space_names::SpaceName,
    subscriptions::{
        Update,
        records::{
            ActivityState, AgentActivity, Link, OpenItem, Record, RepositoryItems, SpaceRecord,
        },
    },
    test_support,
    threads::Thread,
    time::UnixTime,
    transcripts::events::{SessionEvents, SessionPage},
};

use crate::{Config, Model, Msg, removals::Removal, replica::Source, starts::StartChoices};

pub const REPOSITORY: &str = "r1";

pub const NOW: i64 = 1_800_000_000;

pub fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// The modes `worker`, which starts a workspace, and `plan`, which starts
/// none, with the agents `installed` and the `default` one.
pub fn start_choices(installed: &[&str], default: Option<&str>) -> StartChoices {
    let mode = |name: &str, worktree| ModeOption {
        name: name.into(),
        worktree,
        branch: worktree,
        repository: true,
    };
    StartChoices {
        modes: vec![mode("worker", true), mode("plan", false)],
        installed: (installed.iter().map(|name| name.parse().unwrap())).collect(),
        default_agent: default.map(|name| name.parse().unwrap()),
    }
}

/// The removal of a workspace with a file of its own, as checked.
pub fn removal(space: &str) -> Removal {
    Removal {
        space: space.into(),
        losses: vec!["Deletes uncommitted changes or untracked files.".to_owned()],
        changed_files: vec!["?? notes.md".to_owned()],
        unsaved: UnsavedWork::All,
        pooled: false,
    }
}

pub fn repository(id: &str, name: &str, last_used: i64) -> Repository {
    let mut repository = test_support::repository(id, Path::new("/src/repo"));
    repository.name = Some(name.to_owned());
    repository.last_used = last_used;
    repository
}

pub fn workspace(id: &str, number: u32, branch: &str, started: i64) -> SpaceRecord {
    let workspace = test_support::workspace(id, REPOSITORY, branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.number = SpaceNumber::new(number);
    space.started_at = at(started);
    SpaceRecord { space, agent: None }
}

pub fn chat(id: &str, number: u32, started: i64) -> SpaceRecord {
    let mut space = test_support::chat(id, Some(REPOSITORY), "chat", Path::new("/src/repo"));
    space.number = SpaceNumber::new(number);
    space.started_at = at(started);
    SpaceRecord { space, agent: None }
}

pub fn named(mut record: SpaceRecord, name: &str) -> SpaceRecord {
    record.space.name = SpaceName::parse(name).unwrap();
    record
}

pub fn with_agent(mut record: SpaceRecord, state: ActivityState, since: i64) -> SpaceRecord {
    record.agent = Some(AgentActivity {
        state,
        agent: Some("claude".into()),
        since: Some(at(since)),
        turn: None,
        thread: None,
    });
    record
}

pub fn post(id: i64, sender: &str, text: &str, created: i64) -> Value {
    let side = if sender == "user" { "holder" } else { "opener" };
    json!({"id": id, "number": id, "created_at": created, "side": side, "sender": sender, "text": text})
}

pub fn thread(
    space_id: &str,
    space_number: u32,
    item: u32,
    held_by_user: bool,
    posts: Vec<Value>,
) -> Thread {
    let holder = match held_by_user {
        true => json!({"kind": "user"}),
        false => json!({"kind": "space", "id": space_id}),
    };
    serde_json::from_value(json!({
        "id": item, "space_number": space_number, "item": item, "space_id": space_id,
        "space": "cache", "kind": "question", "name": "Which layout?", "opener": "space",
        "holder": holder, "created_at": 0, "posts": posts,
    }))
    .unwrap()
}

pub fn opened_by_user(
    space_id: &str,
    space_number: u32,
    item: u32,
    posts: &[(&str, &str)],
) -> Thread {
    let posts: Vec<Value> = (posts.iter().enumerate())
        .map(|(index, (side, text))| {
            let sender = if *side == "opener" { "user" } else { "space" };
            json!({"id": index + 1, "number": index + 1, "created_at": 0, "side": side, "sender": sender, "text": text})
        })
        .collect();
    serde_json::from_value(json!({
        "id": item, "space_number": space_number, "item": item, "space_id": space_id,
        "space": "cache", "kind": "request", "name": "Tidy the cache", "opener": "user",
        "holder": {"kind": "space", "id": space_id}, "created_at": 0, "posts": posts,
    }))
    .unwrap()
}

pub fn approval(space_id: &str, space_number: u32, item: u32) -> ApprovalRequest {
    serde_json::from_value(json!({
        "number": format!("{space_number}.{item}"), "space_number": space_number, "item": item,
        "space_id": space_id, "space": "cache", "target": "port/web", "name": "port/web",
        "specification": {"env": "PORT", "on_conflict": "auto", "preferred": 8080, "range": [8000, 9000]},
        "lifetime": "lease", "reason": "Serve the preview", "status": "pending",
        "created_at": 0, "decided_at": null, "active": true,
    }))
    .unwrap()
}

pub fn issue_proposal(space_id: &str, space_number: u32, item: u32) -> ApprovalRequest {
    let issue = json!({
        "assignees": [], "attachments": [], "body": "Login fails on Safari.",
        "labels": ["type/bug"], "milestone": null, "title": "Fix login",
    });
    serde_json::from_value(json!({
        "number": format!("{space_number}.{item}"), "space_number": space_number, "item": item,
        "space_id": space_id, "space": "cache", "target": "issue_open", "name": "issue",
        "specification": {"issue": issue, "link": false}, "lifetime": "lease", "reason": "",
        "status": "pending", "created_at": 0, "decided_at": null, "active": true,
        "warnings": ["No type label"],
    }))
    .unwrap()
}

/// An unread alert of `kind` from Shoal to the user, about the space `w1`.
pub fn alert(seq: i64, kind: &str, text: &str) -> Alert {
    serde_json::from_value(json!({
        "id": seq, "seq": seq, "created_at": seq, "kind": kind, "sender": "shoal",
        "space": "fix", "space_id": "w1", "message": text, "read": false,
    }))
    .unwrap()
}

pub fn message(seq: i64, to: &SpaceRecord, text: &str, created: i64) -> Alert {
    serde_json::from_value(json!({
        "id": seq, "seq": seq, "created_at": created, "kind": "message", "sender": "user",
        "recipient": {"number": to.space.number, "id": to.space.id, "name": to.space.name},
        "message": text, "read": false,
    }))
    .unwrap()
}

pub fn pr(space_id: &str, number: u64, state: &str, checks: Value) -> Link {
    serde_json::from_value(json!({
        "id": format!("pr-{number}"), "space_id": space_id, "kind": "pr",
        "url": format!("https://git.example.com/owner/repo/pulls/{number}"),
        "relation": "assigned", "title": format!("PR {number}"), "state": state,
        "head": null, "checks": checks, "conflict": false, "lookup_errors": [],
    }))
    .unwrap()
}

pub fn model() -> Model {
    Model::new(Config::default(), at(NOW), None).0
}

pub fn model_with(records: Vec<Record>) -> Model {
    let mut model = model();
    model.update(snapshot(records));
    model
}

pub fn snapshot(mut records: Vec<Record>) -> Msg {
    records.push(Record::Repository(repository(REPOSITORY, "shoal", 1)));
    Msg::Records {
        source: Source::local(),
        update: Update::Snapshot {
            records,
            resynced: false,
        },
        at: at(NOW),
    }
}

pub fn changed(record: Record) -> Msg {
    Msg::Records {
        source: Source::local(),
        update: Update::Changed(Box::new(record)),
        at: at(NOW),
    }
}

pub fn space(record: SpaceRecord) -> Record {
    Record::Space(Box::new(record))
}

pub fn demo(space: &str, name: &str, kind: &str, machine: Option<&str>) -> Running {
    let url = (kind == "web").then_some("http://localhost:8080");
    let viewer = (kind == "simulator").then(|| json!({"tool": "serve-sim"}));
    let machine = machine.map(|machine| json!({"id": machine, "name": machine}));
    serde_json::from_value(json!({
        "workspace_id": space, "workspace": "fix", "execution_id": "e1", "started_at": 0,
        "has_run": true, "kind": kind, "url": url, "viewer": viewer, "machine": machine,
        "id": "l1", "name": name, "host": "zmx",
    }))
    .unwrap()
}

pub fn open_item(kind: &str, number: u64, title: &str) -> OpenItem {
    let path = match kind {
        "issue" => "issues",
        _ => "pull",
    };
    serde_json::from_value(json!({
        "repository_id": REPOSITORY,
        "item": {
            "kind": kind,
            "number": number,
            "url": format!("https://forge.example/team/shoal/{path}/{number}"),
            "title": title,
            "state": "open",
            "labels": [],
        },
        "spaces": [],
        "queued": [],
        "blocks": [],
    }))
    .unwrap()
}

pub fn open_items(items: Vec<OpenItem>, read_at: Option<i64>, error: Option<&str>) -> Msg {
    let repository = REPOSITORY.parse().unwrap();
    let mut records = vec![Record::OpenItems(RepositoryItems {
        repository_id: REPOSITORY.parse().unwrap(),
        read_at: read_at.map(at),
        error: error.map(str::to_owned),
    })];
    records.extend(
        items
            .into_iter()
            .map(|item| Record::OpenItem(Box::new(item))),
    );
    Msg::Records {
        source: Source::open_items(&repository),
        update: Update::Snapshot {
            records,
            resynced: false,
        },
        at: at(NOW),
    }
}

pub const SESSION_FILE: &str = "/sessions/one.jsonl";

pub fn session_events(kinds: Vec<Value>) -> SessionEvents {
    session_events_of(SESSION_FILE, kinds)
}

pub fn session_events_of(file: &str, kinds: Vec<Value>) -> SessionEvents {
    session_events_from(file, 0, kinds)
}

pub fn session_events_from(file: &str, from: u64, kinds: Vec<Value>) -> SessionEvents {
    let events = events_at(file, from, kinds);
    serde_json::from_value(json!({
        "file": file,
        "identity": {"device": 1, "inode": 1, "head": 1},
        "from": from, "to": from + events.len() as u64 * 100, "events": events,
    }))
    .unwrap()
}

pub fn session_end(kinds: Vec<Value>) -> SessionEvents {
    session_events_from(SESSION_FILE, agent_sessions::PAGE, kinds)
}

pub fn session_page(file: &str, page: u64, kinds: Vec<Value>) -> SessionPage {
    let start = page * agent_sessions::PAGE;
    let mut events = events_at(file, start, kinds);
    let end = start + events.len() as u64 * 100;
    events.reverse();
    serde_json::from_value(json!({
        "file": file,
        "identity": {"device": 1, "inode": 1, "head": 1},
        "page": page, "records": {"start": start, "end": end}, "events": events,
    }))
    .unwrap()
}

fn events_at(file: &str, from: u64, kinds: Vec<Value>) -> Vec<Value> {
    (kinds.into_iter().enumerate())
        .map(|(index, mut kind)| {
            kind["file"] = json!(file);
            kind["offset"] = json!(from + index as u64 * 100);
            kind
        })
        .collect()
}

pub fn prompted(text: &str) -> Value {
    json!({"type": "user_message", "text": text})
}

pub fn replied(text: &str) -> Value {
    json!({"type": "assistant_text", "text": text})
}

pub fn called(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "tool_call", "id": id, "name": name,
        "input": {"body": "inline", "value": input}})
}

pub fn answered(id: &str, output: &str, is_error: bool) -> Value {
    json!({"type": "tool_result", "id": id, "is_error": is_error,
        "output": {"body": "inline", "value": output}})
}

pub fn followed_session(space: &str, session: &str) -> Msg {
    let session = serde_json::from_value(json!({
        "agent": "claude", "session": session, "current": true,
        "integration": "claude", "space": space,
    }))
    .unwrap();
    Msg::SessionFollowed {
        space: space.into(),
        session: Box::new(session),
    }
}
