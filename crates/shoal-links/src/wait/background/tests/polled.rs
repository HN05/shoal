use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde_json::json;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::link::{LinkKind, Selection},
    updates::{SnapshotState, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::SpaceEvent,
    model::{LinkedItem, Relation},
    space_names::SpaceSelector,
};

use crate::stand_in::fixture::{Fixture, commented, stored, unserved_item};

/// A workspace that watches the PR `pr`, all on a forge that serves nothing.
async fn watching(pr: &str) -> (Fixture, SpaceId) {
    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "fix").await.id;
    fixture.watch(&id, pr).await;
    (fixture, id)
}

/// An open item titled `title`.
fn titled(title: &str) -> Snapshot {
    let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
        "details": {"title": title, "body": "", "labels": [], "assignees": []}});
    stored(SnapshotState::Open, record)
}

/// An item in `state` with nothing on it.
fn ended(state: SnapshotState) -> Snapshot {
    let record = json!({"comments": {}, "checks": {}, "conflict": null, "errors": {}});
    stored(state, record)
}

#[tokio::test]
async fn background_activity_uses_its_own_baseline_and_publishes_events() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    fixture
        .record_background(&id, vec![(pr.clone(), commented("first"))])
        .await;
    assert!(!fixture.item_activity_recorded(&id).await);

    fixture
        .record_background(&id, vec![(pr.clone(), commented("second"))])
        .await;
    let events = fixture.events(&id).await;
    let activity = (events.iter()).find_map(|details| match &details.event {
        SpaceEvent::ItemActivity { item_activity } => Some(&**item_activity),
        _ => None,
    });
    let activity = activity.expect("background activity event");
    assert_eq!(activity.kind, LinkKind::Pr);
    assert_eq!(activity.url, pr);
    assert_eq!(activity.update.kind, UpdateKind::Comment);
}

#[tokio::test]
async fn a_linked_item_takes_the_title_the_forge_reports() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let issue = unserved_item("issues/7");
    let assigned = (id.clone(), issue.clone());
    let link = move |tx: &shoal_store::Write<'_>| {
        use crate::issue::details::{self, Details};
        let (id, issue) = &assigned;
        details::link(tx, id, issue);
        let before = Details {
            title: Some("Before".to_owned()),
            ..Details::default()
        };
        details::keep(tx, id, issue, before)
    };
    fixture.store.write(link).await.unwrap();
    let titles = || {
        let links = fixture.space_links(&id);
        (links.prs[0].title.clone(), links.issues[0].title.clone())
    };

    // The background poll's first read of a PR linked without a title gives
    // it one, and a watch's read of a renamed one renames it.
    let observed = vec![(pr.clone(), titled("Fix")), (issue, titled("Bug"))];
    fixture.record_background(&id, observed).await;
    assert_eq!(titles(), (Some("Fix".into()), Some("Bug".into())));
    let renamed = vec![(pr, titled("Fix it"))];
    fixture.record_pr_activity(&id, renamed).await.unwrap();
    assert_eq!(titles(), (Some("Fix it".into()), Some("Bug".into())));
}

#[tokio::test]
async fn a_failed_first_background_read_leaves_the_baseline_to_the_next() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let refused = anyhow::anyhow!("connection refused");
    for snapshot in [
        Snapshot::unread_item(LinkKind::Pr, &refused),
        commented("first"),
    ] {
        fixture
            .record_background(&id, vec![(pr.clone(), snapshot)])
            .await;
    }
    assert!(!fixture.item_activity_recorded(&id).await);
}

#[tokio::test]
async fn background_activity_does_not_repeat_an_unchanged_baseline_failure() {
    let pr = unserved_item("pulls/1");
    let (fixture, id) = watching(&pr).await;
    let failed = stored(
        SnapshotState::Open,
        json!({"comments": {}, "checks": {}, "conflict": null,
            "errors": {"forge": "temporarily unavailable"}}),
    );
    for _ in 0..2 {
        fixture
            .record_background(&id, vec![(pr.clone(), failed.clone())])
            .await;
    }
    assert!(!fixture.item_activity_recorded(&id).await);
}

#[tokio::test]
async fn polls_stop_looking_up_items_whose_activity_ended() {
    let (pr, issue, run) = (
        unserved_item("pulls/1"),
        unserved_item("issues/9"),
        unserved_item("actions/runs/7"),
    );
    let (mut fixture, id) = watching(&pr).await;
    let linked = (id.clone(), issue.clone());
    let link = move |tx: &shoal_store::Write<'_>| {
        crate::issue::details::link(tx, &linked.0, &linked.1);
        Ok(())
    };
    fixture.store.write(link).await.unwrap();
    let related = LinkedItem {
        url: run.parse().unwrap(),
        title: None,
    };
    let recorded = fixture
        .links
        .record_items(&id, vec![(Relation::Related, related)]);
    recorded.await.unwrap();
    // Nothing serves the items, so looking one up fails.
    let unfiltered = Selection::default();
    let poll = async |fixture: &Fixture| {
        let (links, daemon) = (&fixture.links, &fixture.daemon);
        links
            .poll_item_activity(daemon, &id, &unfiltered, None)
            .await
    };
    assert!(poll(&fixture).await.is_err());

    let ends: Vec<(String, _)> = vec![
        (pr, ended(SnapshotState::Merged)),
        (issue, ended(SnapshotState::Closed)),
        (run, ended(SnapshotState::Failed)),
    ];
    // The background poll stops only once its baseline records the ends too.
    let (observed, baseline) = (id.clone(), ends.clone());
    let save = move |tx: &shoal_store::Write<'_>| {
        for (url, read) in &baseline {
            crate::wait::background::save_observation(tx, &observed, url, read)?;
        }
        Ok(())
    };
    fixture.store.write(save).await.unwrap();
    let updates = fixture
        .record_activity(&id, ends, &Selection::default())
        .await;
    let deliveries = updates
        .unwrap()
        .into_iter()
        .map(|update| update.delivery)
        .collect();
    let selector = SpaceSelector::id(&id);
    let acknowledged =
        (fixture.links).acknowledge_pr_updates(&fixture.daemon, &selector, deliveries);
    acknowledged.await.unwrap();
    assert!(poll(&fixture).await.is_err());

    shoal_protocol::test_support::finish(&mut fixture.daemon.workspaces[0]);
    assert!(poll(&fixture).await.unwrap().is_empty());
    fixture
        .links
        .poll_linked_item_activity(&fixture.daemon)
        .await
        .unwrap();
}

/// A run in `state`, as a poll observes it.
fn run_snapshot(state: SnapshotState) -> Snapshot {
    ended(state)
}

/// A workspace that relates the run `run`.
async fn relating(run: &str) -> (Fixture, SpaceId) {
    let mut fixture = Fixture::new("").await;
    let id = fixture.workspace("workspace", "runs").await.id;
    let related = LinkedItem {
        url: run.parse().unwrap(),
        title: None,
    };
    let recorded = fixture
        .links
        .record_items(&id, vec![(Relation::Related, related)]);
    recorded.await.unwrap();
    (fixture, id)
}

#[tokio::test]
async fn background_activity_records_a_run_finish_a_watch_delivered_first() {
    let run = unserved_item("actions/runs/7");
    let (fixture, id) = relating(&run).await;
    let running = vec![(run.clone(), run_snapshot(SnapshotState::Running))];
    fixture.record_background(&id, running).await;

    // A watch sees the run finish and delivers it before the background poll.
    let runs = Selection {
        kind: Some(LinkKind::Ci),
        input: None,
    };
    let finished = || vec![(run.clone(), run_snapshot(SnapshotState::Finished))];
    let delivered = fixture
        .record_activity(&id, finished(), &runs)
        .await
        .unwrap();
    assert_eq!(delivered.len(), 1, "{delivered:?}");
    let selector = SpaceSelector::id(&id);
    let delivery = vec![delivered[0].delivery.clone()];
    let acknowledged = (fixture.links).acknowledge_pr_updates(&fixture.daemon, &selector, delivery);
    acknowledged.await.unwrap();
    // The background poll still records the finish on its own baseline.
    fixture.record_background(&id, finished()).await;
    let events = fixture.events(&id).await;
    let completed = events.iter().any(|details| {
        matches!(&details.event, SpaceEvent::ItemActivity { item_activity: activity }
            if activity.url == run && activity.update.kind == UpdateKind::CiCompleted)
    });
    assert!(completed);
}

#[tokio::test]
async fn a_watch_reports_each_attempt_of_a_linked_run() {
    let run = unserved_item("actions/runs/7");
    let (fixture, id) = relating(&run).await;
    let observe = async |state: SnapshotState| {
        let observations = vec![(run.clone(), run_snapshot(state))];
        let all = Selection::default();
        let updates = fixture
            .record_activity(&id, observations, &all)
            .await
            .unwrap();
        let deliveries = updates
            .iter()
            .map(|update| update.delivery.clone())
            .collect();
        let selector = SpaceSelector::id(&id);
        let acknowledged =
            (fixture.links).acknowledge_pr_updates(&fixture.daemon, &selector, deliveries);
        acknowledged.await.unwrap();
        (updates.into_iter())
            .map(|update| update.kind)
            .collect::<Vec<_>>()
    };
    assert!(observe(SnapshotState::Running).await.is_empty());
    assert_eq!(
        observe(SnapshotState::Failed).await,
        [UpdateKind::CiCompleted]
    );
    // A rerun opens the same run again, and its finish is reported anew.
    assert!(observe(SnapshotState::Running).await.is_empty());
    assert_eq!(
        observe(SnapshotState::Finished).await,
        [UpdateKind::CiCompleted]
    );
}

#[tokio::test]
async fn the_background_poll_reads_spaces_together() {
    use crate::issue::{Assignment, Sharing};

    // Once linked, each workspace's issue is answered only once both are
    // being read.
    let arrived = shoal_forge::test_support::together(2);
    let polling = Arc::new(AtomicBool::new(false));
    let polled = polling.clone();
    let server = shoal_forge::test_support::Server::start(move |request| {
        let Some(number) = (request.line).strip_prefix("GET /api/v1/repos/team/repo/issues/")
        else {
            return (404, Vec::new(), Vec::new());
        };
        if number.contains("/comments") || number.contains("/dependencies") {
            return (200, Vec::new(), "[]".into());
        }
        // A refusal that is not sent again, so a read alone fails the poll.
        if polled.load(Ordering::SeqCst) && !arrived() {
            return (400, Vec::new(), Vec::new());
        }
        let issue = json!({"number": number.parse::<u64>().unwrap(), "title": "Fix",
            "state": "open"});
        (200, Vec::new(), issue.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    for number in [1, 2] {
        let name = format!("issue-{number}");
        let workspace = fixture.workspace(&name, &name).await;
        let issue = format!("http://{host}/team/repo/issues/{number}");
        let assignment = Assignment {
            title: Some("Fix".into()),
            assigner: shoal_protocol::model::Actor::Agent,
            sharing: Sharing::Asked(shoal_protocol::links::issue::Claim::Sole),
        };
        let selector = SpaceSelector::id(&workspace.id);
        let input = issue.parse().unwrap();
        let assigned = fixture
            .links
            .set_issue(&fixture.daemon, &selector, &input, assignment);
        assigned.await.unwrap();
    }
    polling.store(true, Ordering::SeqCst);
    fixture
        .links
        .poll_linked_item_activity(&fixture.daemon)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_chat_is_polled_as_a_workspace_is() {
    let mut fixture = Fixture::new("").await;
    let chat = fixture.chat("chat", Some("repo"), "chat").await;
    let spaces = fixture.links.polled_spaces(&fixture.daemon).await.unwrap();
    assert!(spaces.iter().any(|space| space.id == chat.id));
}

fn merged_pr_forge(visible: Arc<AtomicBool>) -> shoal_forge::test_support::Server {
    shoal_forge::test_support::Server::start(move |request| {
        let posted = visible.load(Ordering::SeqCst);
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/pulls/1" => json!({
                "number": 1, "title": "Fix", "state": "closed", "merged": true,
                "head": {"ref": "topic", "sha": "head"}, "base": {"ref": "main"}
            }),
            "GET /api/v1/repos/team/repo/issues/1/comments" if posted => {
                json!([{"id": 2, "body": "Follow up", "user": {"login": "lee"}}])
            }
            "GET /api/v1/repos/team/repo/pulls/1/reviews" if posted => {
                json!([{"id": 3, "state": "COMMENT", "body": "Finding", "user": {"login": "bot"}}])
            }
            "GET /api/v1/repos/team/repo/issues/1/comments"
            | "GET /api/v1/repos/team/repo/pulls/1/reviews" => json!([]),
            "GET /api/v1/repos/team/repo/commits/head/status" => {
                let status = if posted { "success" } else { "pending" };
                json!({"total_count": 1, "statuses": [{"context": "ci", "status": status}]})
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

#[tokio::test]
async fn a_poll_queues_comments_reviews_and_checks_after_the_agent_takes_the_merge() {
    let posted = Arc::new(AtomicBool::new(false));
    let server = merged_pr_forge(posted.clone());
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    let id = fixture.chat("chat", Some("repo"), "chat").await.id;
    fixture
        .watch(&id, &format!("http://{host}/team/repo/pulls/1"))
        .await;
    let poll = async || {
        fixture
            .links
            .poll_linked_item_activity(&fixture.daemon)
            .await
            .unwrap();
        fixture.pending_pr_activity(&id).await.unwrap()
    };

    let merge = poll().await;
    assert_eq!(merge.len(), 1, "{merge:?}");
    assert_eq!(merge[0].kind, UpdateKind::Merged);
    fixture.acknowledge(&id, &merge).await;

    posted.store(true, Ordering::SeqCst);
    let updates = poll().await;
    assert_eq!(updates.len(), 2, "{updates:?}");
    assert_eq!(updates[0].kind, UpdateKind::Comment);
    let message = &updates[0].message;
    assert!(message.contains("new comment from lee"), "{message}");
    assert!(message.contains("new review from bot"), "{message}");
    assert_eq!(updates[1].kind, UpdateKind::CiCompleted);
    assert_eq!(updates[1].check.as_ref().unwrap().name, "ci");
    fixture.acknowledge(&id, &updates).await;
    let repeated = poll().await;
    assert!(repeated.is_empty(), "{repeated:?}");
}

#[tokio::test]
async fn one_read_delivers_a_comment_to_a_workspace_and_a_chat() {
    use shoal_forge::test_support::Server;

    let server = Server::start(|request| {
        let body = match request.line.split('?').next().unwrap() {
            "GET /api/v1/repos/team/repo/issues/1" => {
                json!({"number":1,"title":"Fix","state":"open"})
            }
            "GET /api/v1/repos/team/repo/issues/1/comments" => json!([{"id":1,"body":"New"}]),
            "GET /api/v1/repos/team/repo/issues/1/dependencies" => json!([]),
            _ => return (404, vec![], vec![]),
        };
        (200, vec![], body.to_string().into())
    });
    let host = &server.host;
    let config =
        format!("[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n");
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let url = format!("http://{host}/team/repo/issues/1");
    let workspace = fixture.workspace("worker", "fix").await.id;
    let chat = fixture.chat("chat", Some("repo"), "chat").await.id;
    for id in [&workspace, &chat] {
        let (owner, issue) = (id.clone(), url.clone());
        fixture
            .store
            .write(move |tx| {
                crate::issue::details::link(tx, &owner, &issue);
                Ok(())
            })
            .await
            .unwrap();
        fixture
            .record_background(id, vec![(url.clone(), titled("Fix"))])
            .await;
    }
    fixture
        .links
        .poll_linked_item_activity(&fixture.daemon)
        .await
        .unwrap();
    for id in [&workspace, &chat] {
        assert!(fixture.item_activity_recorded(id).await, "{id}");
        let updates = fixture
            .links
            .pending_activity(id, std::slice::from_ref(&url))
            .await
            .unwrap();
        assert!(
            updates
                .iter()
                .any(|update| update.kind == UpdateKind::Comment),
            "{updates:?}"
        );
    }
    let requests = server.received();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.line.contains("/issues/1"))
            .count(),
        3,
        "{requests:?}"
    );
}
