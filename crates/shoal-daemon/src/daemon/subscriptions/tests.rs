use super::others::{Records, changes};
use super::*;
use crate::{
    daemon::{notifications::AlertKind, test_daemon::TestDaemon},
    protocol::{self, Request, SubscriptionMethod},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::references::WrittenIn;
use shoal_protocol::subscriptions::records::{Record, RecordKey, RecordKind, Topic};

fn repository(id: &str, name: &str) -> (RecordKey, (Record, serde_json::Value)) {
    let record = Record::Repository(crate::model::Repository {
        id: id.into(),
        number: 1.into(),
        path: "/repo".into(),
        source: "/repo".into(),
        last_used: 0,
        name: Some(name.into()),
        workspaces_dir: "/tmp/shoal/repo".into(),
        contribution: false,
        shared_url: None,
    });
    let value = serde_json::to_value(&record).unwrap();
    (record.key(), (record, value))
}

#[test]
fn changes_name_each_new_changed_and_removed_record() {
    let before: Records = [
        repository("a", "a"),
        repository("b", "b"),
        repository("c", "c"),
    ]
    .into_iter()
    .collect();
    let after: Records = [
        repository("a", "a"),
        repository("b", "renamed"),
        repository("d", "d"),
    ]
    .into_iter()
    .collect();
    let named: Vec<_> = changes(&before, &after)
        .into_iter()
        .map(|body| match body {
            Body::RecordChanged(record) => format!("changed {}", record.key().id),
            Body::RecordRemoved(key) => {
                assert_eq!(key.kind, RecordKind::Repository);
                format!("removed {}", key.id)
            }
            body => panic!("unexpected {body:?}"),
        })
        .collect();
    assert_eq!(named, ["changed b", "changed d", "removed c"]);
}

#[tokio::test]
async fn a_large_snapshot_arrives_in_pages() {
    let daemon = TestDaemon::start().await;
    for n in 0..200 {
        let message = format!("{n}: {}", "x".repeat(1000));
        daemon
            .manager
            .coordination
            .notify(&*daemon.manager, None, AlertKind::CleanupFailed, message)
            .await;
    }
    let stream = daemon.raw().await;
    let (reader, mut writer) = stream.into_split();
    let mut reader = tokio::io::BufReader::new(reader);
    let subscribe = SubscriptionMethod::Subscribe {
        topics: vec![Topic::Alerts],
        log: None,
        open_items: Vec::new(),
    };
    let request = Request {
        scope: None,
        ..Request::new(subscribe)
    };
    protocol::write(&mut writer, &request).await.unwrap();
    let mut frames = 0;
    let mut records = 0;
    loop {
        let response: protocol::Response = protocol::read(&mut reader).await.unwrap();
        let Body::Records(page) = response.body else {
            panic!("expected the snapshot: {response:?}");
        };
        frames += 1;
        records += page.len();
        if !response.more {
            break;
        }
    }
    assert!(frames > 1, "{frames} frames");
    assert_eq!(records, 200);
}

async fn seen_records(manager: &Arc<Manager>, caller: &Caller, topics: &[Topic]) -> Vec<Record> {
    let topics = topics.iter().copied().collect();
    let others = Others::new(
        None,
        None,
        open_items::OpenItemFollows::default(),
        None,
        None,
    );
    let (_, _, records) = seen(manager, caller, &topics, &others).await.unwrap();
    records
        .members()
        .map(|member| member.record.clone())
        .collect()
}

/// How many of the user's alerts a snapshot of alerts holds for `caller`.
async fn users_alerts_seen(manager: &Arc<Manager>, caller: &Caller) -> usize {
    let records = seen_records(manager, caller, &[Topic::Alerts]).await;
    (records.iter())
        .filter(|record| matches!(record, Record::Alert(alert) if alert.recipient.is_none()))
        .count()
}

#[tokio::test]
async fn a_scoped_snapshot_holds_the_users_alerts_as_notifications_allows() {
    use crate::daemon::{scope::Caller, test_support};

    let (_temp, manager) = test_support::manager().await;
    let master = test_support::chat(&manager, "master", "orchestrate", None, None).await;
    let below = test_support::chat(&manager, "below", "chat", None, Some(&master.id)).await;
    (manager.coordination)
        .notify(&*manager, None, AlertKind::CleanupFailed, "failed")
        .await;
    // A master session's `notifications` is direct, and a chat's deny.
    let (master, below) = (Caller::of_space(master.id), Caller::of_space(below.id));
    assert_eq!(users_alerts_seen(&manager, &master).await, 1);
    assert_eq!(users_alerts_seen(&manager, &below).await, 0);
    assert_eq!(users_alerts_seen(&manager, Caller::root()).await, 1);
}

/// A scoped snapshot holds the spaces its caller reads, a sibling among
/// them, but only the threads of the spaces it controls.
#[tokio::test]
async fn a_scoped_snapshot_holds_a_read_sibling_but_not_its_threads() {
    use crate::daemon::{scope::Caller, test_support};

    let (_temp, manager) = test_support::manager().await;
    let own = test_support::chat(&manager, "own", "chat", None, None).await;
    let sibling = test_support::chat(&manager, "sibling", "chat", None, None).await;
    test_support::ask(&manager, &sibling.id, "Which database?").await;
    let taken = async |caller: &Caller| {
        let records = seen_records(&manager, caller, &[Topic::Spaces, Topic::Threads]).await;
        let spaces = (records.iter())
            .any(|record| matches!(record, Record::Space(space) if space.space.id == sibling.id));
        let threads = (records.iter()).any(
            |record| matches!(record, Record::Thread(thread) if thread.space_id == sibling.id),
        );
        (spaces, threads)
    };
    assert_eq!(
        taken(&Caller::of_space(own.id.clone())).await,
        (true, false)
    );
    assert_eq!(taken(Caller::root()).await, (true, true));
}

/// The bodies a subscription of `caller` to `topics` sends for the
/// changes `apply` makes after its snapshot.
async fn sent_after(
    manager: &Arc<Manager>,
    caller: Caller,
    topics: &[Topic],
    apply: impl AsyncFnOnce(),
) -> Vec<Body> {
    let topics: HashSet<Topic> = topics.iter().copied().collect();
    let subscriber = Subscriber {
        keeper: None,
        manager: manager.clone(),
        caller,
        scope: None,
    };
    let others = Others::new(
        None,
        None,
        open_items::OpenItemFollows::default(),
        None,
        None,
    );
    let mut changes = manager.view.changes();
    let sent = subscriber.first(&topics, &others).await.unwrap();
    apply().await;
    manager.view.current().await.unwrap();
    let mut pending = Pending::default();
    pending.drain(&mut changes);
    let (bodies, _) = (subscriber.sends(&topics, &others, &sent, &pending))
        .await
        .unwrap();
    bodies
}

fn spaces_put(bodies: &[Body]) -> Vec<SpaceId> {
    (bodies.iter())
        .filter_map(|body| match body {
            Body::RecordChanged(Record::Space(record)) => Some(record.space.id.clone()),
            _ => None,
        })
        .collect()
}

fn threads_put(bodies: &[Body]) -> Vec<SpaceId> {
    (bodies.iter())
        .filter_map(|body| match body {
            Body::RecordChanged(Record::Thread(thread)) => Some(thread.space_id.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_space_that_enters_a_scoped_callers_control_arrives_with_its_threads() {
    use crate::daemon::test_support;

    let (_temp, manager) = test_support::manager().await;
    let own = test_support::chat(&manager, "own", "chat", None, None).await;
    let caller = Caller::of_space(own.id.clone());
    let (mut child, mut stranger) = (None, None);
    let topics = [Topic::Spaces, Topic::Threads];
    let bodies = sent_after(&manager, caller, &topics, async || {
        let below = test_support::chat(&manager, "child", "chat", None, Some(&own.id)).await;
        let beyond = test_support::chat(&manager, "stranger", "chat", None, None).await;
        test_support::ask(&manager, &below.id, "Which database?").await;
        test_support::ask(&manager, &beyond.id, "Which cache?").await;
        (child, stranger) = (Some(below), Some(beyond));
    })
    .await;
    let (child, stranger) = (child.unwrap().id, stranger.unwrap().id);
    let spaces = spaces_put(&bodies);
    assert!(spaces.contains(&child), "{spaces:?}");
    let threads = threads_put(&bodies);
    assert_eq!(
        threads,
        [child],
        "the stranger {stranger}'s thread stays out"
    );
}

/// A token revoked after the request's check, before the subscription
/// watches the store, still ends the subscription once its snapshot is
/// sent.
#[tokio::test]
async fn a_token_revoked_before_the_subscription_watches_ends_it() {
    use crate::daemon::{scope::Caller, test_support};
    use shoal_protocol::space_names::SpaceSelector;

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "revoked", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let token = manager.spaces.issue_scope(&selector).await.unwrap();
    (manager.spaces.revoke_scope(&selector, token.clone()))
        .await
        .unwrap();
    let subscriber = Subscriber {
        keeper: None,
        manager: manager.clone(),
        caller: Caller::of_space(chat.id.clone()),
        scope: Some(token),
    };
    let asked = Asked {
        topics: vec![Topic::Spaces],
        log: None,
        open_items: Vec::new(),
    };
    let (_client, stream) = tokio::net::UnixStream::pair().unwrap();
    let startup = Arc::new(tokio::sync::RwLock::new(())).read_owned().await;

    let run = subscriber.run(stream, 1, asked, startup);

    let ended = tokio::time::timeout(std::time::Duration::from_secs(30), run).await;
    ended.expect("the revoked subscription ends").unwrap();
}

/// A token revoked once the snapshot is sent ends the subscription,
/// though the revocation changes no record of the view.
#[tokio::test]
async fn a_token_revoked_while_subscribed_ends_the_subscription() {
    use crate::daemon::{scope::Caller, test_support};
    use shoal_protocol::progress::ProgressChange;
    use shoal_protocol::space_names::SpaceSelector;

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "revoked", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let token = manager.spaces.issue_scope(&selector).await.unwrap();
    let subscriber = Subscriber {
        keeper: None,
        manager: manager.clone(),
        caller: Caller::of_space(chat.id.clone()),
        scope: Some(token.clone()),
    };
    let asked = Asked {
        topics: vec![Topic::Spaces],
        log: None,
        open_items: Vec::new(),
    };
    let (client, stream) = tokio::net::UnixStream::pair().unwrap();
    let startup = Arc::new(tokio::sync::RwLock::new(())).read_owned().await;
    let run = tokio::spawn(subscriber.run(stream, 1, asked, startup));
    let mut client = tokio::io::BufReader::new(client);
    let snapshot: protocol::Response = protocol::read(&mut client).await.unwrap();
    assert!(matches!(snapshot.body, Body::Records(_)), "{snapshot:?}");
    // The subscription checks its token before it sends a change, so once
    // the change arrives, only the revocation can wake the next check.
    let status = ProgressChange::Status(Some("Reproduced".into()));
    (manager.spaces.set_progress(&*manager, &selector, status))
        .await
        .unwrap();
    let changed: protocol::Response = protocol::read(&mut client).await.unwrap();
    assert!(
        matches!(changed.body, Body::RecordChanged(_)),
        "{changed:?}"
    );

    (manager.spaces.revoke_scope(&selector, token))
        .await
        .unwrap();

    let refusal: protocol::Response = protocol::read(&mut client).await.unwrap();
    assert!(
        matches!(
            refusal.body,
            Body::Error {
                code: ErrorCode::ScopeDenied,
                ..
            }
        ),
        "{refusal:?}"
    );
    run.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_subscription_carries_no_read_alert_the_view_keeps() {
    use crate::daemon::test_support;
    use shoal_protocol::protocol::AlertTarget;
    use shoal_protocol::space_names::SpaceSelector;

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "told", "chat", None, None).await;
    let to = AlertTarget::Space {
        space: SpaceSelector::id(&chat.id),
    };
    let sent = (manager.coordination)
        .send_alert(
            &*manager,
            Caller::root(),
            to,
            crate::daemon::alerts::Outgoing {
                message: "Rebase onto main".into(),
                written_in: WrittenIn::HERE,
                attachments: Vec::new(),
                wake: false,
            },
        )
        .await
        .unwrap();
    let marked = test_support::marked(&manager, sent.alerts[0]).await;
    (manager.coordination)
        .mark_alerts_read(
            &*manager,
            Caller::root(),
            vec![marked],
            Default::default(),
            None,
        )
        .await
        .unwrap();
    let held = manager.shown_alerts().await.unwrap();
    assert_eq!(held.len(), 1, "the view keeps the read alert");
    let carried = seen_records(&manager, Caller::root(), &[Topic::Alerts]).await;
    assert!(carried.is_empty(), "{carried:?}");
}

#[tokio::test]
async fn a_subscription_carries_no_request_once_decided() {
    use crate::daemon::test_support;
    use shoal_daemon_base::approval_requests::ApprovalRequestExt;
    use shoal_protocol::approvals::{
        ApprovalRequest, DecisionStatus, HoldSpecification, Specification, Target,
    };
    use shoal_protocol::config::repo::Lifetime;

    let (_temp, manager) = test_support::manager().await;
    let chat = test_support::chat(&manager, "asking", "chat", None, None).await;
    let mut request = ApprovalRequest::new(
        &chat.id,
        Target::Hold("review".into()),
        "review",
        Specification::Hold(HoldSpecification {
            hold: "review".into(),
        }),
        Lifetime::Workspace,
        Some("keep it"),
    );
    request.key = "review".into();
    let save = |request: ApprovalRequest| {
        manager
            .store
            .write(move |tx| shoal_coordination::test_support::save_request(tx, &request))
    };
    save(request.clone()).await.unwrap();
    let pending = seen_records(&manager, Caller::root(), &[Topic::Approvals]).await;
    assert_eq!(pending.len(), 1, "{pending:?}");
    request.status = DecisionStatus::Approved;
    let bodies = sent_after(
        &manager,
        Caller::root().clone(),
        &[Topic::Approvals],
        async || {
            save(request.clone()).await.unwrap();
        },
    )
    .await;
    assert!(
        matches!(bodies.as_slice(), [Body::RecordRemoved(key)] if key.id == "review"),
        "{bodies:?}"
    );
    assert_eq!(manager.shown_approvals(None).await.unwrap().len(), 1);
}

/// A feed that reads `0` once and then nothing more.
struct Listed(Vec<shoal_protocol::forge::items::item::Item>);

impl shoal_daemon_base::open_items::Feed for Listed {
    fn feed(
        self: Arc<Self>,
        _origin: String,
        sink: shoal_daemon_base::open_items::Sink,
    ) -> futures_util::future::BoxFuture<'static, ()> {
        Box::pin(async move {
            sink.read(self.0.clone(), crate::time::UnixTime::from_seconds(60));
            std::future::pending().await
        })
    }
}

/// A queued launch's blockers change no record of the view, so the
/// subscription learns of them through the queue listing's watch.
#[tokio::test]
async fn a_queued_launch_s_cleared_blocker_reaches_its_open_item() {
    use crate::daemon::agent_service::tests::queue::{register, request};
    use crate::daemon::{scope::Caller, test_support};
    use crate::model::QueueRequest;
    use crate::state::BlockerKind;
    use shoal_daemon_base::blockers::Lookup;
    use shoal_protocol::forge::items::{item, link::ItemKind, reference::ItemInput};
    use shoal_protocol::progress::Blocker;
    use shoal_protocol::subscriptions::records::Record;

    const PR: &str = "https://forge.example/team/repo/pull/8";
    const BLOCKER: &str = "https://forge.example/team/repo/issues/1";
    let (temp, manager) = test_support::manager().await;
    let repository = register(&manager, &temp, "repo").await;
    let mut launch = request(&manager, &repository, "launch", false).await;
    launch.start.pr = Some(ItemInput::Url(PR.parse().unwrap()));
    let launch = QueueRequest {
        blockers: vec![Blocker::Issue(BLOCKER.parse().unwrap())],
        ..launch
    };
    (manager.agents.queue_add(&*manager, launch)).await.unwrap();
    let pr = item::Item {
        kind: ItemKind::Pr,
        number: 8,
        url: PR.parse().unwrap(),
        title: "Fix the login".into(),
        state: item::ItemState::Open,
        labels: Vec::new(),
        assignees: Vec::new(),
        milestone: None,
        pr: None,
    };
    let lists = Arc::new(shoal_daemon_base::open_items::OpenItemLists::default());
    let mut following = lists.follow(PR, Arc::new(Listed(vec![pr])));
    following.changed().await.unwrap();
    let follows = open_items::OpenItemFollows::of(repository.id.clone(), following);
    let listing = shoal_agents::queued_starts::watch_listing(&manager.agents, &*manager);
    let mut others = Others::new(None, None, follows, None, Some(listing));
    let topics = HashSet::from([Topic::Spaces]);
    let blockers = async |others: &Others| {
        let caller = Caller::root();
        let current = manager.view.current().await.unwrap();
        let sight = Sight::load(&manager, caller, &topics, true).await.unwrap();
        let records = others.records(&manager, caller, &current, &sight);
        let open = (records.await.unwrap().into_values())
            .find_map(|(record, _)| match record {
                Record::OpenItem(open) => Some(open),
                _ => None,
            })
            .unwrap();
        (open.queued.iter())
            .flat_map(|queued| queued.blockers.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(blockers(&others).await, [BLOCKER]);

    let cleared = Lookup::Cleared("it closed".into());
    let lookups = [((BlockerKind::Issue, BLOCKER.to_owned()), cleared)].into();
    (manager.agents.forget_cleared_launch_blockers(&lookups))
        .await
        .unwrap();

    let refreshed = tokio::time::timeout(std::time::Duration::from_secs(30), others.changed());
    refreshed.await.expect("the listing never woke").unwrap();
    assert_eq!(blockers(&others).await, Vec::<String>::new());
}
