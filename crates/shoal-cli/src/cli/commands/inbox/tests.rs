use super::{Inbox, Item};
use crate::cli::commands::inbox::ItemExt;
use crate::time::UnixTime;
use crate::{cli::output::Palette, model::CheckoutSync};

#[test]
fn a_lone_sync_failure_names_its_repository() {
    let inbox = Inbox {
        items: vec![Item::SyncFailed {
            sync: CheckoutSync {
                repository_id: "r1".into(),
                synced_at: None,
                failing_since: Some(UnixTime::from_seconds(1)),
                error: Some("could not refresh main\nmore".into()),
            },
        }],
        spaces: Vec::new(),
        view: None,
        home: "/home/me".into(),
    };
    let repositories = [("r1".to_owned(), "app".to_owned())];
    let rows = inbox.rows(&repositories, Palette::stdout(true), None);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains("app"), "{rows:?}");
    assert!(rows[0].contains("could not refresh main"), "{rows:?}");
    assert!(!rows[0].contains("more"), "{rows:?}");
}

#[test]
fn a_thread_notes_its_latest_recommendation_and_files() {
    use shoal_protocol::surfaces::Surface;
    let file = |id, name: &str| shoal_protocol::files::SentFile {
        id,
        space: "w1".into(),
        name: name.into(),
        title: None,
        copy: shoal_protocol::files::KeptCopy::Here {
            path: format!("/files/{name}").into(),
        },
    };
    let thread: shoal_protocol::threads::Thread = serde_json::from_value(serde_json::json!({
        "id": 1, "space_number": 2, "item": 3, "space_id": "w1", "space": "cache",
        "kind": "question", "name": "Which layout?", "opener": "space",
        "holder": {"kind": "user"}, "created_at": 0,
        "posts": [{
            "id": 1, "number": 1, "created_at": 0, "side": "opener", "sender": "space",
            "text": "A or B?", "ui": Surface::choices(&["A".into(), "B".into()], Some("A"), None),
            "files": [file(1, "a.png"), file(2, "b.png")],
        }],
    }))
    .unwrap();
    assert_eq!(
        super::thread_note(&thread),
        "recommends A; files: a.png, b.png"
    );
    let item = Item::Thread {
        thread: Box::new(thread),
    };
    assert_eq!(item.kind().0, "thread s2/t3");
}

#[test]
fn an_item_shows_its_spaces_mode_in_its_own_column() {
    let space: crate::model::Space = serde_json::from_value(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
        "id": "c", "repository_id": "r1", "name": "repo-plan-7", "agent": "claude",
        "mode": "plan", "running": true, "started_at": 0,
    }))
    .unwrap();
    let inbox = Inbox {
        items: vec![Item::Done {
            space: space.clone(),
        }],
        spaces: vec![space],
        view: None,
        home: "/home/me".into(),
    };
    let rows = inbox.rows(&[], Palette::stdout(true), None);
    assert_eq!(rows, ["finished  repo-plan-7  plan"]);
}

#[test]
fn a_space_without_a_worktree_whose_agent_needs_input_is_listed() {
    let chat = |id: &str, state: &str, running: bool| -> crate::model::Space {
        let agent = match running {
            true => serde_json::json!({"state": "running", "turn": state}),
            false => serde_json::json!({"state": "stopped"}),
        };
        serde_json::from_value(serde_json::json!({
            "space_state": {"presence": {"state": "ready"}, "agent": agent, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "checkout", "path": "/repo"},
            "id": id, "repository_id": "r1", "name": id, "agent": "claude",
            "running": running, "started_at": 0,
            "agent_state": {"state": state, "since": 0},
        }))
        .unwrap()
    };
    let chats = [
        chat("asking", "waiting", true),
        chat("working", "working", true),
        chat("stopped", "waiting", false),
    ];
    let listed: Vec<String> = super::space_items(&chats)
        .into_iter()
        .map(|item| match item {
            Item::NeedsInput { space } => space.id.into(),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(listed, ["asking"]);
}

#[test]
fn a_space_shoal_brings_back_is_listed_asleep_with_what_wakes_it() {
    let chat = |id: &str, asleep: serde_json::Value| -> crate::model::Space {
        let agent = match &asleep {
            serde_json::Value::Null => serde_json::json!({"state": "running"}),
            asleep => {
                serde_json::json!({"state": "asleep", "cause": asleep["cause"]})
            }
        };
        serde_json::from_value(serde_json::json!({
            "space_state": {"presence": {"state": "ready"}, "agent": agent, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "checkout", "path": "/repo"},
            "id": id, "number": 4, "repository_id": "r1", "name": id, "agent": "claude",
            "running": true, "started_at": 0, "asleep": asleep,
        }))
        .unwrap()
    };
    let asleep = serde_json::json!({
        "cause": {"kind": "pressure", "load": "memory"},
        "between_turns": true,
    });
    let mut chats = [
        chat("asleep", asleep),
        chat("awake", serde_json::Value::Null),
    ];
    let items = super::space_items(&chats);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind().0, "asleep");
    let text = items[0].text(std::path::Path::new("/home/me"));
    for part in ["critical memory pressure", "an update arrives for it"] {
        assert!(text.contains(part), "{text}");
    }
    let note = items[0].note();
    assert!(note.contains("shoal attach s4"), "{note}");
    chats[0].sleep = Some(crate::state::Sleep::Manual);
    let items = super::space_items(&chats);
    let note = items[0].note();
    assert!(note.contains("shoal sleep s4 --undo"), "{note}");
    let text = items[0].text(std::path::Path::new("/home/me"));
    assert!(!text.contains("wakes once"), "{text}");
}

#[test]
fn marks_wait_in_the_inbox_only_while_their_agent_is_not_working() {
    let mark = crate::model::ReviewMark {
        kind: None,
        url: None,
        created_at: UnixTime::EPOCH,
        warnings: Vec::new(),
    };
    let agent = |state: &str| serde_json::json!({"state": state, "since": 0});
    let workspace = |id: &str, state: &str| -> crate::model::Workspace {
        let mut workspace: crate::model::Workspace = serde_json::from_value(serde_json::json!({
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "running", "turn": state}, "work": {"blocked": false}, "retention": []},
            "started_at": 0, "worktree_id": id, "workdir": {"kind": "worktree", "path": "/w", "id": id, "branch": id},
            "id": id, "repository_id": "r1", "name": id, "path": "/w", "branch": id,
            "state": "ready", "agent_state": agent(state),
            "checkout": {"state": "created", "base": {"commit": "abc"}, "git_dir": "/admin"},
        }))
        .unwrap();
        workspace.review = vec![mark.clone()];
        workspace
    };
    let chat = |id: &str, state: &str| -> crate::model::Space {
        let mut chat: crate::model::Space = serde_json::from_value(serde_json::json!({
            "space_state": {"presence": {"state": "ready"}, "agent": {"state": "running", "turn": state}, "work": {"blocked": false}, "retention": []},
            "workdir": {"kind": "checkout", "path": "/repo"},
            "id": id, "repository_id": "r1", "name": id, "agent": "claude",
            "running": true, "started_at": 0, "agent_state": agent(state),
        }))
        .unwrap();
        chat.review = vec![mark.clone()];
        chat
    };
    let with = |space: crate::model::Space, key: &str, value: serde_json::Value| {
        let mut json = serde_json::to_value(space).unwrap();
        json["space_state"][key] = value;
        serde_json::from_value::<crate::model::Space>(json).unwrap()
    };
    let done = |space| {
        let work = serde_json::json!({"blocked": false, "done": {"head": "", "cleanup": true, "integrated": false}});
        with(space, "work", work)
    };
    let stopped = |space| with(space, "agent", serde_json::json!({"state": "none"}));
    let spaces = [
        workspace("working", "working").into(),
        workspace("idle", "idle").into(),
        chat("chat working", "working"),
        chat("chat idle", "idle"),
        done(chat("chat finished", "idle")),
        stopped(done(chat("chat finished and stopped", "idle"))),
    ];
    let marked = |items: Vec<Item>| -> Vec<String> {
        (items.into_iter())
            .filter_map(|item| match item {
                Item::Ready { space, .. } => Some(space.id.into()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(marked(super::space_items(&spaces)), ["idle", "chat idle"]);
}

#[test]
fn another_machines_thread_names_its_machine() {
    let view: shoal_protocol::hub::directory::HubView = serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "machines": [
            {"id": "desk", "number": 1, "kind": "machine", "name": "desk", "joined_at": 0,
             "connected": true, "hub": true},
            {"id": "laptop", "number": 2, "kind": "machine", "name": "laptop", "joined_at": 0,
             "connected": true, "hub": false},
        ],
        "spaces": [{
            "machine": "laptop",
            "id": "remote",
            "number": 4,
            "name": "port",
            "status": "needs-input",
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
            "threads": [{
                "id": 1, "space_number": 4, "item": 1, "space_id": "remote", "space": "port",
                "kind": "question", "name": "Which database?", "opener": "space",
                "holder": {"kind": "user"}, "created_at": 0,
                "posts": [{"id": 1, "number": 1, "created_at": 0, "side": "opener", "sender": "space",
                           "text": "Postgres or SQLite?"}],
            }],
        }],
    }))
    .unwrap();
    let items = super::elsewhere::items(Some(&view), |_| true);
    // Each item names its own need, without its space's others.
    assert!(items.iter().all(|item| matches!(
        item,
        Item::Elsewhere { space, .. } if space.space.threads.is_empty()
    )));
    let inbox = Inbox {
        items,
        spaces: Vec::new(),
        view: Some(view),
        home: "/home/me".into(),
    };
    let rows = inbox.rows(&[], Palette::stdout(true), None);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows[0].starts_with("thread s4/t1") && rows[0].contains(" port  m2 laptop"),
        "{rows:?}"
    );
    assert!(rows[0].contains("Which database?"), "{rows:?}");
    assert!(rows[1].starts_with("needs input"), "{rows:?}");
}

fn sample_items(samples: &[shoal_protocol::test_support::states::Sample]) -> Inbox {
    let spaces: Vec<_> = samples.iter().map(|sample| sample.space.clone()).collect();
    Inbox {
        items: super::space_items(&spaces),
        spaces,
        view: None,
        home: "/home/me".into(),
    }
}

#[test]
fn the_inbox_shows_what_each_state_asks_of_the_user() {
    let inbox = sample_items(&shoal_protocol::test_support::states::samples());
    let repositories = [("repo".to_owned(), "repo".to_owned())];
    let rows = inbox.rows(&repositories, Palette::stdout(true), None);
    assert_eq!(
        rows,
        [
            "needs input  needs input",
            "needs input  chat needs input",
            "blocked      blocked           issue https://forge.example/o/r/issues/1: Needs it",
            "blocked      chat blocked      issue https://forge.example/o/r/issues/1: Needs it",
            "failed       failed setup",
            "asleep       stopped asleep    idle while the user is away; wakes once an update arrives for it  wake it now with shoal attach s8 or shoal queue start s8",
            "asleep       chat asleep       idle while the user is away; wakes once an update arrives for it  wake it now with shoal attach s28 or shoal queue start s28",
            "ready        ready",
            "ready        chat ready",
            "finished     chat done",
        ]
    );
}

#[test]
fn a_thread_outliving_the_space_it_was_opened_in_is_listed_by_a_party_that_numbers_it() {
    let chat: crate::model::Space = serde_json::from_value(serde_json::json!({
        "space_state": {"presence": {"state": "ready"}, "agent": {"state": "none"}, "work": {"blocked": false}, "retention": []},
        "workdir": {"kind": "checkout", "path": "/repo"},
        "id": "holder", "repository_id": "r1", "name": "holder", "agent": "claude",
        "running": false, "started_at": 0,
    }))
    .unwrap();
    let thread: shoal_protocol::threads::Thread = serde_json::from_value(serde_json::json!({
        "id": 1, "space_number": 4, "item": 2, "space_id": "removed", "space": "removed",
        "kind": "question", "name": "Which layout?", "opener": "user",
        "holder": {"kind": "space", "id": "holder"}, "created_at": 0, "posts": [],
        "numbers": [{"space_id": "holder", "space_number": 4, "item": 2}],
    }))
    .unwrap();
    let items = super::decision_items([thread], Vec::new(), &[chat], |_| false);
    assert_eq!(items.len(), 1);
}

#[test]
fn another_machines_thread_waits_once_under_a_listed_space_that_numbers_it() {
    let copy = |number: u32| {
        serde_json::json!({
            "id": 1, "space_number": number, "item": 1, "space_id": "origin", "space": "origin",
            "kind": "question", "name": "Which database?", "opener": "space",
            "holder": {"kind": "user"}, "created_at": 0,
            "posts": [{"id": 1, "number": 1, "created_at": 0, "side": "opener", "sender": "space",
                       "text": "Postgres or SQLite?"}],
            "numbers": [
                {"space_id": "origin", "space_number": 4, "item": 1},
                {"space_id": "holder", "space_number": 5, "item": 1},
            ],
        })
    };
    let space = |id: &str, number: u32| {
        serde_json::json!({
            "machine": "laptop", "id": id, "number": number, "name": id, "status": "working",
            "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
            "threads": [copy(number)],
        })
    };
    let view: shoal_protocol::hub::directory::HubView = serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "machines": [],
        "spaces": [space("origin", 4), space("holder", 5)],
    }))
    .unwrap();
    let under = |keeps: &dyn Fn(&shoal_protocol::hub::directory::Listed) -> bool| {
        (super::elsewhere::items(Some(&view), keeps).into_iter())
            .map(|item| match item {
                Item::Elsewhere { space, .. } => space.space.id.to_string(),
                _ => "other".into(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(under(&|_| true), ["origin"]);
    assert_eq!(
        under(&|listed| listed.space.id.as_str() == "holder"),
        ["holder"]
    );
}
