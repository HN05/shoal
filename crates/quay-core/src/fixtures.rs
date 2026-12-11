//! Records and models the core's tests build on.
use std::path::Path;

use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    alerts::Alert,
    approvals::ApprovalRequest,
    demos::Running,
    model::Repository,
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

use crate::{Config, Model, Msg, replica::Source};

pub const REPOSITORY: &str = "r1";

/// The time the fixtures' models start at.
pub const NOW: i64 = 1_800_000_000;

pub fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

pub fn repository(id: &str, name: &str, last_used: i64) -> Repository {
    let mut repository = test_support::repository(id, Path::new("/src/repo"));
    repository.name = Some(name.to_owned());
    repository.last_used = last_used;
    repository
}

/// The ready workspace `id`, numbered `number`, of [`REPOSITORY`] on the
/// branch `branch`, started at `started`.
pub fn workspace(id: &str, number: u32, branch: &str, started: i64) -> SpaceRecord {
    let workspace = test_support::workspace(id, REPOSITORY, branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.number = SpaceNumber::new(number);
    space.started_at = at(started);
    SpaceRecord { space, agent: None }
}

/// The chat `id`, numbered `number`, of [`REPOSITORY`].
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
    });
    record
}

/// A post of `sender` (`user`, `space` or `shoal`) for [`thread`], whose
/// space opened it: the user posts as its holder, anyone else as its
/// opener.
pub fn post(id: i64, sender: &str, text: &str, created: i64) -> Value {
    let side = if sender == "user" { "holder" } else { "opener" };
    json!({"id": id, "created_at": created, "side": side, "sender": sender, "text": text})
}

/// The question `space_number.item` of the space `space_id`, held by the
/// user or else by the space.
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

/// The thread `space_number.item` the user opened with the space
/// `space_id`, which holds it, with posts of `(side, text)`.
pub fn opened_by_user(
    space_id: &str,
    space_number: u32,
    item: u32,
    posts: &[(&str, &str)],
) -> Thread {
    let posts: Vec<Value> = (posts.iter().enumerate())
        .map(|(index, (side, text))| {
            let sender = if *side == "opener" { "user" } else { "space" };
            json!({"id": index + 1, "created_at": 0, "side": side, "sender": sender, "text": text})
        })
        .collect();
    serde_json::from_value(json!({
        "id": item, "space_number": space_number, "item": item, "space_id": space_id,
        "space": "cache", "kind": "request", "name": "Tidy the cache", "opener": "user",
        "holder": {"kind": "space", "id": space_id}, "created_at": 0, "posts": posts,
    }))
    .unwrap()
}

/// The pending request `space_number.item` of `space_id` for a port, which
/// the user decides.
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

/// The pending proposal `space_number.item` of `space_id` to open the
/// issue "Fix login", which the user decides.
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

/// The unread message `text` the user sent to `to`'s agent.
pub fn message(seq: i64, to: &SpaceRecord, text: &str, created: i64) -> Alert {
    serde_json::from_value(json!({
        "id": seq, "seq": seq, "created_at": created, "kind": "message", "sender": "user",
        "recipient": {"number": to.space.number, "id": to.space.id, "name": to.space.name},
        "message": text, "read": false,
    }))
    .unwrap()
}

/// The PR `number` that `space_id` links, in `state`, with `checks`.
pub fn pr(space_id: &str, number: u64, state: &str, checks: Value) -> Link {
    serde_json::from_value(json!({
        "id": format!("pr-{number}"), "space_id": space_id, "kind": "pr",
        "url": format!("https://git.example.com/owner/repo/pulls/{number}"),
        "relation": "assigned", "title": format!("PR {number}"), "state": state,
        "head": null, "checks": checks, "conflict": false, "lookup_errors": [],
    }))
    .unwrap()
}

/// A model at [`NOW`] that knows nothing yet.
pub fn model() -> Model {
    Model::new(Config::default(), at(NOW), None).0
}

/// A model at [`NOW`] that received a snapshot of `records` and the
/// repository [`REPOSITORY`].
pub fn model_with(records: Vec<Record>) -> Model {
    let mut model = model();
    model.update(snapshot(records));
    model
}

/// The local daemon's snapshot of `records` and the repository
/// [`REPOSITORY`], reported at [`NOW`].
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

/// The local daemon's report at [`NOW`] that `record` changed.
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

/// The demo `name` of `kind` that workspace `space` runs, on the machine
/// `machine` names, else here. A web demo serves on port 8080 there, and a
/// simulator demo has a viewer.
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

/// The open item `number` of [`REPOSITORY`], an issue or a PR, that Shoal
/// does nothing about.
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

/// The subscription to [`REPOSITORY`]'s open items reporting `items`, read
/// at `read_at` with the latest read's `error`, at [`NOW`].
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

/// The session file the events of [`session_events`] come from.
pub const SESSION_FILE: &str = "/sessions/one.jsonl";

/// Events of [`SESSION_FILE`], one per record: each of `kinds` is an
/// event's fields without its place.
pub fn session_events(kinds: Vec<Value>) -> SessionEvents {
    session_events_of(SESSION_FILE, kinds)
}

pub fn session_events_of(file: &str, kinds: Vec<Value>) -> SessionEvents {
    session_events_from(file, 0, kinds)
}

/// The events of the records of `file` from `from` on, one record each.
pub fn session_events_from(file: &str, from: u64, kinds: Vec<Value>) -> SessionEvents {
    let events = events_at(file, from, kinds);
    serde_json::from_value(json!({
        "file": file,
        "identity": {"device": 1, "inode": 1, "head": 1},
        "from": from, "to": from + events.len() as u64 * 100, "events": events,
    }))
    .unwrap()
}

/// The events of the records of [`SESSION_FILE`] from its second page on:
/// what a follow tells of a file two pages long.
pub fn session_end(kinds: Vec<Value>) -> SessionEvents {
    session_events_from(SESSION_FILE, agent_sessions::PAGE, kinds)
}

/// `page` of `file`, whose records make `kinds`, oldest first.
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

/// The follow's report that it reads the events of `session` of `space`.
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
