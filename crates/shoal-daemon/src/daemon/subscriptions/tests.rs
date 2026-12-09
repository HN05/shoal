use super::*;
use crate::{
    daemon::{notifications::AlertKind, test_daemon::TestDaemon},
    protocol::{self, Request, SubscriptionMethod},
};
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

/// How many of the user's alerts a snapshot of alerts holds for `caller`.
async fn users_alerts_seen(manager: &Manager, caller: &Caller) -> usize {
    let topics = snapshot::Topics::new(&[Topic::Alerts], None);
    let follows = open_items::OpenItemFollows::default();
    let records = (snapshot::take(manager, caller, &topics, &follows))
        .await
        .unwrap();
    (records.values())
        .filter(|(record, _)| matches!(record, Record::Alert(alert) if alert.recipient.is_none()))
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
    let topics = snapshot::Topics::new(&[Topic::Spaces, Topic::Threads], None);
    let follows = open_items::OpenItemFollows::default();
    let taken = async |caller: &Caller| {
        let records = (snapshot::take(&manager, caller, &topics, &follows))
            .await
            .unwrap();
        let spaces = (records.values()).any(
            |(record, _)| matches!(record, Record::Space(space) if space.space.id == sibling.id),
        );
        let threads = (records.values()).any(
            |(record, _)| matches!(record, Record::Thread(thread) if thread.space_id == sibling.id),
        );
        (spaces, threads)
    };
    assert_eq!(
        taken(&Caller::of_space(own.id.clone())).await,
        (true, false)
    );
    assert_eq!(taken(Caller::root()).await, (true, true));
}
