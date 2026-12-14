use std::sync::{Arc, Mutex};

use serde_json::json;
use shoal_daemon_base::callers::Caller;
use shoal_forge::test_support::Server;
use shoal_forge_types::{
    items::link::{LinkKind, Selection},
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::SpaceEvent, links::issue::Claim, model::Relation, space_names::SpaceSelector,
};

use crate::{
    stand_in::{StandInRecords, fixture::Fixture, ready_marks::Unmarked, tree::Apart},
    wait::{
        followed::{awaits_activity, watches_open_pr},
        merge_lookups::merge_lookups,
    },
};

#[derive(Clone, Copy)]
struct Pull {
    state: SnapshotState,
    comments: Option<u32>,
}

fn serve(pull: Arc<Mutex<Pull>>) -> Server {
    Server::start(move |request| {
        let Pull { state, comments } = *pull.lock().unwrap();
        let merged = state == SnapshotState::Merged;
        let state = if merged { "closed" } else { state.as_str() };
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/pulls/1" => json!({
                "number": 1, "title": "Fix", "state": state, "merged": merged,
                "head": {"ref": "topic", "sha": "head"}, "base": {"ref": "main"},
                "merge_commit_sha": "0123456789abcdef0123456789abcdef01234567"
            }),
            "GET /api/v1/repos/team/repo/issues/1/comments" => {
                let Some(count) = comments else {
                    return (403, Vec::new(), Vec::new());
                };
                (1..=count)
                    .map(|id| json!({"id": id, "body": format!("Note {id}"), "user": {"login": "lee"}}))
                    .collect()
            }
            "GET /api/v1/repos/team/repo/pulls/1/reviews" => json!([{
                "id": 2, "state": "COMMENT", "body": "Please rebase", "user": {"login": "kim"}
            }]),
            "GET /api/v1/repos/team/repo/issues/1/timeline"
            | "GET /api/v1/repos/team/repo/pulls/1/commits" => json!([]),
            "GET /api/v1/repos/team/repo/commits/head/status" => {
                json!({"total_count": 0, "statuses": []})
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

async fn related(host: &str) -> (Fixture, [SpaceId; 2]) {
    let config = format!(
        "[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n[pr]\nwatch_merge_runs = true\n"
    );
    let records = StandInRecords {
        tree: Box::new(Apart),
        ready_marks: Box::new(Unmarked),
        ..StandInRecords::default()
    };
    let mut fixture = Fixture::over(&config, records).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let workspace = fixture.workspace("worker", "fix").await.id;
    let chat = fixture.chat("chat", Some("repo"), "chat").await.id;
    for id in [&workspace, &chat] {
        link(&fixture, id, Relation::Related).await;
    }
    (fixture, [workspace, chat])
}

async fn link(fixture: &Fixture, id: &SpaceId, relation: Relation) {
    fixture
        .links
        .link_item(
            &fixture.daemon,
            &SpaceSelector::id(id),
            LinkKind::Pr,
            &"1".parse().unwrap(),
            relation,
            Some("Fix".into()),
            Claim::Sole,
            Caller::root(),
        )
        .await
        .unwrap();
}

async fn delivered(fixture: &Fixture, id: &SpaceId, expected: UpdateKind) {
    let (links, daemon) = (&fixture.links, &fixture.daemon);
    let delivery = links
        .agent_updates(daemon, &SpaceSelector::id(id))
        .await
        .unwrap();
    let updates = delivery.updates;
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, expected, "{updates:?}");
    for kind in [None, Some(LinkKind::Pr)] {
        let selection = Selection { kind, input: None };
        let watched = links
            .poll_item_activity(daemon, id, &selection, None)
            .await
            .unwrap();
        assert_eq!(watched, updates);
    }
    fixture.acknowledge(id, &updates).await;
}

#[tokio::test]
async fn related_pr_activity_reaches_workspace_and_chat_hooks_and_watches() {
    use SnapshotState::{Closed, Merged, Open};
    let pull = Arc::new(Mutex::new(Pull {
        state: Open,
        comments: Some(1),
    }));
    let server = serve(pull.clone());
    let (mut fixture, spaces) = related(&server.host).await;
    for (state, comments, expected) in [
        (Open, 2, UpdateKind::Comment),
        (Closed, 2, UpdateKind::Closed),
        (Open, 2, UpdateKind::Reopened),
        (Merged, 2, UpdateKind::Merged),
        (Merged, 3, UpdateKind::Comment),
    ] {
        *pull.lock().unwrap() = Pull {
            state,
            comments: Some(comments),
        };
        fixture
            .links
            .poll_linked_item_activity(&fixture.daemon)
            .await
            .unwrap();
        for id in &spaces {
            delivered(&fixture, id, expected).await;
            let records = fixture.store.state();
            assert_eq!(watches_open_pr(&records, id).unwrap(), state == Open);
            assert_eq!(awaits_activity(&records, id).unwrap(), state == Open);
            assert!(merge_lookups(&records, id).is_empty());
        }
    }
    shoal_protocol::test_support::finish(&mut fixture.daemon.workspaces[0]);
    let before = server.received().len();
    let spaces = fixture.links.polled_spaces(&fixture.daemon).await.unwrap();
    let done = spaces.iter().find(|space| space.done()).unwrap();
    let poll = fixture
        .links
        .poll_space_item_activity(&fixture.daemon, done)
        .await;
    poll.outcome.unwrap();
    assert_eq!(server.received().len(), before);
}

#[tokio::test]
async fn a_related_merge_a_watch_took_before_the_first_poll_is_logged_once() {
    let pull = Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    }));
    let server = serve(pull.clone());
    let (fixture, spaces) = related(&server.host).await;
    shoal_core::test_support::git(&fixture.checkout, &["checkout", "-q", "--detach"]);
    pull.lock().unwrap().state = SnapshotState::Merged;
    let prs = Selection {
        kind: Some(LinkKind::Pr),
        input: None,
    };
    for id in &spaces {
        let updates = fixture
            .links
            .poll_item_activity(&fixture.daemon, id, &prs, None)
            .await
            .unwrap();
        assert_eq!(updates.len(), 1, "{updates:?}");
        assert_eq!(updates[0].kind, UpdateKind::Merged);
        fixture.acknowledge(id, &updates).await;
    }
    for _ in 0..2 {
        fixture
            .links
            .poll_linked_item_activity(&fixture.daemon)
            .await
            .unwrap();
    }
    for id in &spaces {
        let events = fixture.events(id).await;
        let changes: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.event {
                SpaceEvent::ItemActivity { item_activity } => Some(item_activity.update.kind),
                _ => None,
            })
            .collect();
        assert_eq!(changes, [UpdateKind::Merged]);
        let pending = fixture
            .links
            .agent_updates(&fixture.daemon, &SpaceSelector::id(id))
            .await
            .unwrap();
        assert!(pending.updates.is_empty(), "{pending:?}");
        assert!(merge_lookups(&fixture.store.state(), id).is_empty());
    }
}

#[tokio::test]
async fn assigning_a_merged_related_pr_tracks_its_runs_without_replaying_the_merge() {
    let pull = Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    }));
    let server = serve(pull.clone());
    let (fixture, [workspace, chat]) = related(&server.host).await;
    pull.lock().unwrap().state = SnapshotState::Merged;
    let (links, daemon) = (&fixture.links, &fixture.daemon);
    links.poll_linked_item_activity(daemon).await.unwrap();
    for id in [&workspace, &chat] {
        delivered(&fixture, id, UpdateKind::Merged).await;
        assert!(!links.awaits_merge_runs(id));
    }

    link(&fixture, &workspace, Relation::Assigned).await;
    assert!(!links.awaits_merge_runs(&workspace));
    cache_default_branch(&fixture);
    links.poll_linked_item_activity(daemon).await.unwrap();
    assert!(links.awaits_merge_runs(&workspace));
    assert!(!links.awaits_merge_runs(&chat));

    link(&fixture, &chat, Relation::Assigned).await;
    assert!(links.awaits_merge_runs(&chat));
    for id in [&workspace, &chat] {
        let pending = links
            .agent_updates(daemon, &SpaceSelector::id(id))
            .await
            .unwrap();
        assert!(pending.updates.is_empty(), "{pending:?}");
    }
}

fn cache_default_branch(fixture: &Fixture) {
    shoal_core::test_support::git(
        &fixture.checkout,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
}

#[tokio::test]
async fn a_done_space_keeps_the_merge_when_assignment_cannot_read_comments() {
    let pull = Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    }));
    let server = serve(pull.clone());
    let (mut fixture, [workspace, _]) = related(&server.host).await;
    cache_default_branch(&fixture);
    pull.lock().unwrap().state = SnapshotState::Merged;
    let links = &fixture.links;
    links
        .poll_linked_item_activity(&fixture.daemon)
        .await
        .unwrap();
    delivered(&fixture, &workspace, UpdateKind::Merged).await;
    shoal_protocol::test_support::finish(&mut fixture.daemon.workspaces[0]);
    pull.lock().unwrap().comments = None;
    link(&fixture, &workspace, Relation::Assigned).await;

    let daemon = &fixture.daemon;
    assert!(links.merge_unseen(daemon, &workspace).await.unwrap());
    assert!(links.merged_unseen(daemon, &workspace).await.unwrap());
    let spaces = links.polled_spaces(daemon).await.unwrap();
    let done = spaces.iter().find(|space| space.done()).unwrap();
    let before = server.received().len();
    links
        .poll_space_item_activity(daemon, done)
        .await
        .outcome
        .unwrap();
    assert!(links.awaits_merge_runs(&workspace));
    assert!(!links.merge_unseen(daemon, &workspace).await.unwrap());
    assert_eq!(server.received().len(), before);
    let pending = links
        .agent_updates(daemon, &SpaceSelector::id(&workspace))
        .await
        .unwrap();
    assert!(pending.updates.is_empty(), "{pending:?}");
}

#[tokio::test]
async fn replacing_a_related_link_with_opened_tracks_the_retained_merge() {
    let pull = Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    }));
    let server = serve(pull.clone());
    let (fixture, [workspace, chat]) = related(&server.host).await;
    cache_default_branch(&fixture);
    pull.lock().unwrap().state = SnapshotState::Merged;
    let (links, daemon) = (&fixture.links, &fixture.daemon);
    links.poll_linked_item_activity(daemon).await.unwrap();
    delivered(&fixture, &workspace, UpdateKind::Merged).await;
    assert!(!links.merged_unseen(daemon, &workspace).await.unwrap());

    link(&fixture, &workspace, Relation::Opened).await;
    assert!(links.merge_unseen(daemon, &workspace).await.unwrap());
    assert!(links.merged_unseen(daemon, &workspace).await.unwrap());
    links.poll_linked_item_activity(daemon).await.unwrap();
    assert!(links.awaits_merge_runs(&workspace));
    assert!(!links.awaits_merge_runs(&chat));
    assert!(!links.merged_unseen(daemon, &workspace).await.unwrap());
}

#[tokio::test]
async fn promoting_a_related_pr_delivers_its_discussion_once_to_workspaces_and_chats() {
    let server = serve(Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    })));
    let (fixture, spaces) = related(&server.host).await;
    for id in &spaces {
        fixture.daemon.agents.lock().unwrap().insert(id.clone());
        link(&fixture, id, Relation::Assigned).await;
        let pending = fixture.pending_pr_activity(id).await.unwrap();
        assert_eq!(pending.len(), 1, "{pending:?}");
        let text = &pending[0].message;
        for part in ["pr1: Fix", "Note 1", "Please rebase"] {
            assert!(text.contains(part), "{text}");
        }
        delivered(&fixture, id, UpdateKind::Assigned).await;
        link(&fixture, id, Relation::Assigned).await;
        let pending = fixture.pending_pr_activity(id).await.unwrap();
        assert!(pending.is_empty(), "{pending:?}");
    }
}

#[tokio::test]
async fn a_poll_after_restart_delivers_an_interrupted_assignment_once() {
    use shoal_protocol::links::pr::{Registration, RegistrationKind};
    use shoal_store::tree::OwnAgents;

    use crate::{assignment::Origin, pr::RegistrationChange};

    let server = serve(Arc::new(Mutex::new(Pull {
        state: SnapshotState::Open,
        comments: Some(1),
    })));
    let (mut fixture, [_, chat]) = related(&server.host).await;
    let watch = Registration {
        kind: RegistrationKind::Watch {
            urls: vec![
                format!("http://{}/team/repo/pulls/1", server.host)
                    .parse()
                    .unwrap(),
            ],
            merged_head: None,
        },
        error: None,
    };
    let change = RegistrationChange::new(Origin::Existing, None, Some(watch), None);
    let (links, id) = (fixture.links.clone(), chat.clone());
    let committed = fixture.store.write(move |tx| {
        let agents = OwnAgents::new([id.clone()], []);
        links.record_change(tx, &id, change, &agents)
    });
    drop(committed.await.unwrap());

    let records = StandInRecords {
        tree: Box::new(Apart),
        ..StandInRecords::default()
    };
    fixture.restart(records).await;
    let poll = || fixture.links.poll_linked_item_activity(&fixture.daemon);
    poll().await.unwrap();
    let updates = fixture.pending_pr_activity(&chat).await.unwrap();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Assigned);
    let text = &updates[0].message;
    assert!(text.contains("Please rebase"), "{text}");
    fixture.acknowledge(&chat, &updates).await;
    poll().await.unwrap();
    let later = fixture.pending_pr_activity(&chat).await.unwrap();
    assert!(later.is_empty(), "{later:?}");
}
