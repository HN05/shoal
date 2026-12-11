use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::link::{LinkKind, Selection},
    updates::{SnapshotState, Update},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

use crate::stand_in::fixture::{Fixture, stored, unserved_item};

/// An open PR at `head` whose checks are in the given states.
fn checks_at(head: &str, checks: &[(&str, &str)]) -> Snapshot {
    let checks = (checks.iter())
        .map(|(name, state)| {
            let check = json!({"name": name, "state": state, "revision": head,
                "complete": *state != "pending"});
            ((*name).to_owned(), check)
        })
        .collect::<serde_json::Map<_, _>>();
    let record = json!({"comments": {}, "checks": checks, "head": head, "conflict": null,
        "errors": {}});
    stored(SnapshotState::Open, record)
}

/// A workspace that watches `pr`.
async fn watching(pr: &str) -> (Fixture, SpaceId) {
    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "fix").await.id;
    fixture.watch(&id, pr).await;
    (fixture, id)
}

/// Queue a background poll's read of `pr` as `snapshot` for the space `id`.
async fn queue(fixture: &Fixture, id: &SpaceId, pr: &str, snapshot: Snapshot) {
    let start = fixture.links.poll_start();
    let observed = vec![(pr.to_owned(), snapshot)];
    let queued = (fixture.links).queue_background_updates(&fixture.daemon, id, observed, start);
    queued.await.unwrap();
}

/// The updates the agent of the space `id` receives now.
async fn delivered(fixture: &Fixture, id: &SpaceId) -> Vec<Update> {
    let selector = SpaceSelector::id(id);
    let updates = fixture.links.agent_updates(&fixture.daemon, &selector);
    updates.await.unwrap().updates
}

#[tokio::test]
async fn an_idle_agent_wakes_once_for_a_heads_passing_checks() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let poll = async |snapshot| {
        queue(&fixture, &id, &pr, snapshot).await;
        delivered(&fixture, &id).await
    };
    let pending = [("fmt", "pending"), ("lint", "pending"), ("test", "pending")];
    assert!(poll(checks_at("a", &pending)).await.is_empty());
    let one = [("fmt", "success"), ("lint", "pending"), ("test", "pending")];
    assert!(poll(checks_at("a", &one)).await.is_empty());
    // A push drops the old head's passes.
    assert!(poll(checks_at("b", &pending)).await.is_empty());
    let two = [("fmt", "success"), ("lint", "success"), ("test", "pending")];
    assert!(poll(checks_at("b", &two)).await.is_empty());
    let all = [("fmt", "success"), ("lint", "success"), ("test", "success")];
    let updates = poll(checks_at("b", &all)).await;
    let messages: Vec<_> = updates
        .iter()
        .map(|update| update.message.as_str())
        .collect();
    assert_eq!(messages, ["fmt: success", "lint: success", "test: success"]);
    assert!((updates.iter()).all(|update| update.delivery == updates[0].delivery));
}

#[tokio::test]
async fn passes_held_past_one_response_are_delivered_in_parts() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let names = (0..40)
        .map(|n| format!("{n:02}{}", "x".repeat(2000)))
        .collect::<Vec<_>>();
    // Each poll passes ten more checks while the last stays pending.
    for passed in [0, 10, 20, 30, 39, 40] {
        let checks = (names.iter().enumerate())
            .map(|(n, name)| {
                (
                    name.as_str(),
                    if n < passed { "success" } else { "pending" },
                )
            })
            .collect::<Vec<_>>();
        queue(&fixture, &id, &pr, checks_at("a", &checks)).await;
    }
    let mut received = Vec::new();
    while received.len() < names.len() {
        let updates = delivered(&fixture, &id).await;
        assert!(!updates.is_empty() && updates.len() < names.len());
        fixture.acknowledge(&id, &updates).await;
        received.extend(updates);
    }
    assert_eq!(received.len(), names.len());
}

/// An `orchestrate` chat without a repository beside the registered
/// repository `repo`, whose forge serves its issues with a comment each,
/// and the repository's URL there.
async fn chat_beside_served_repository() -> (
    Fixture,
    shoal_forge::test_support::Server,
    SpaceSelector,
    String,
) {
    let server = shoal_forge::test_support::Server::start(|request| {
        let Some(path) = (request.line)
            .strip_prefix("GET /api/v1/repos/team/repo/issues/")
            .and_then(|path| path.split_whitespace().next())
        else {
            return (404, Vec::new(), Vec::new());
        };
        let body = match path.split_once('/') {
            Some((_, "comments")) => json!([{"id": 1, "user": {"login": "dev"},
                "body": "Reproduced", "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z"}]),
            Some((_, "dependencies")) => json!([]),
            Some(_) => return (404, Vec::new(), Vec::new()),
            None => json!({"number": path.parse::<u64>().unwrap(), "title": "Fix",
                "state": "open"}),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let host = server.host.clone();
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let origin = format!("http://{host}/team/repo");
    fixture.origin(&origin);
    let chat = fixture.chat("master", None, "orchestrate").await;
    (fixture, server, SpaceSelector::id(&chat.id), origin)
}

#[tokio::test]
async fn a_chat_without_a_repository_watches_an_item_by_its_url() {
    let (fixture, _forge, chat, origin) = chat_beside_served_repository().await;
    let issue = format!("{origin}/issues/3");
    let selection = Selection {
        kind: Some(LinkKind::Issue),
        input: Some(issue.parse().unwrap()),
    };
    let wait = |selection, named| {
        fixture
            .links
            .wait_items(&fixture.daemon, &chat, selection, named, Some(60))
    };
    let updates = wait(&selection, None).await.unwrap();
    assert_eq!(updates.updates[0].url, issue);
    // A repository nobody registered is read from no chat, whichever
    // repository it names besides.
    let elsewhere = Selection {
        kind: Some(LinkKind::Issue),
        input: Some(issue.replace("/repo/", "/other/").parse().unwrap()),
    };
    let repo = RepositoryId::from("repo");
    for named in [None, Some(&repo)] {
        let refused = wait(&elsewhere, named).await.unwrap_err().to_string();
        assert!(refused.contains("no registered repository"), "{refused}");
    }
}

#[tokio::test]
async fn a_chat_without_a_repository_watches_a_number_in_the_named_repository() {
    let (fixture, _forge, chat, origin) = chat_beside_served_repository().await;
    let selection = Selection {
        kind: Some(LinkKind::Issue),
        input: Some("4".parse().unwrap()),
    };
    let wait = |selection, named| {
        fixture
            .links
            .wait_items(&fixture.daemon, &chat, selection, named, Some(60))
    };
    let error = wait(&selection, None).await.unwrap_err().to_string();
    assert!(error.contains("--repo"), "{error}");
    let repo = RepositoryId::from("repo");
    let updates = wait(&selection, Some(&repo)).await.unwrap();
    assert_eq!(updates.updates[0].url, format!("{origin}/issues/4"));
    // A kind selects what is queued below the chat, in any repository.
    let issues = Selection {
        kind: Some(LinkKind::Issue),
        input: None,
    };
    let error = wait(&issues, Some(&repo)).await.unwrap_err().to_string();
    assert!(error.contains("item number"), "{error}");
}
