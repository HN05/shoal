use shoal_daemon::test_daemon::{HANG, TestDaemon};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{EventCursor, ShoalEvent, ShoalEventDetails, ShoalEventKind};
use shoal_protocol::log::{LogEntry, LogFilter, LogTopic};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::subscriptions::Update;
use shoal_protocol::subscriptions::records::{Record, RecordKey, RecordKind};
use shoal_protocol::time::UnixTime;

use crate::connection::Connector;
use crate::test_daemon::Connect as _;

use super::{LogEvent, LogStream, Unseen};

fn record(id: i64) -> Record {
    Record::LogEntry(Box::new(LogEntry::Shoal(Box::new(ShoalEvent {
        id: EventCursor::new(id),
        created_at: UnixTime::from_seconds(id),
        details: ShoalEventDetails::new(ShoalEventKind::ConfigReloaded),
    }))))
}

fn snapshot(ids: &[i64], resynced: bool) -> Update {
    Update::Snapshot {
        records: ids.iter().copied().map(record).collect(),
        resynced,
    }
}

fn ids(entries: &[LogEntry]) -> Vec<i64> {
    entries.iter().map(|entry| entry.id().id()).collect()
}

#[test]
fn a_resync_gives_only_the_entries_after_the_last_given() {
    let mut unseen = Unseen::default();
    assert_eq!(ids(&unseen.entries(snapshot(&[1, 2], false))), [1, 2]);
    let changed = Update::Changed(Box::new(record(3)));
    assert_eq!(ids(&unseen.entries(changed)), [3]);
    let resync = snapshot(&[2, 3, 4, 5], true);
    assert_eq!(ids(&unseen.entries(resync)), [4, 5]);
}

#[test]
fn a_removal_gives_no_entry() {
    let mut unseen = Unseen::default();
    let key = RecordKey {
        kind: RecordKind::LogEntry,
        id: "1".into(),
    };
    assert!(unseen.entries(Update::Removed(key)).is_empty());
}

fn topic(space: &SpaceId) -> LogTopic {
    LogTopic {
        space: Some(SpaceSelector::id(space)),
        filter: LogFilter::Entries,
        limit: 50,
    }
}

async fn next(stream: &mut LogStream<Connector>) -> LogEntry {
    tokio::time::timeout(HANG, stream.next())
        .await
        .unwrap()
        .unwrap()
}

async fn next_event(stream: &mut LogStream<Connector>) -> LogEvent {
    tokio::time::timeout(HANG, stream.next_event())
        .await
        .unwrap()
        .unwrap()
}

async fn rename(daemon: &TestDaemon, space: &SpaceId, name: &str) {
    (daemon.manager.spaces)
        .rename_space(&SpaceSelector::id(space), &name.to_owned().into())
        .await
        .unwrap();
}

fn renamed_to(entry: &LogEntry) -> &str {
    let LogEntry::Event(event) = entry else {
        panic!("expected a rename: {entry:?}");
    };
    &event.details.name
}

#[tokio::test]
async fn a_log_stream_gives_each_entry_once_across_a_restart() {
    let mut daemon = TestDaemon::start().await;
    let workspace = daemon.workspace("own").await;
    let topic = topic(&workspace.id);
    let logged = super::log(&daemon.connector(), topic.space.clone(), topic.filter, 50)
        .await
        .unwrap();
    assert!(!logged.is_empty());
    let mut stream = LogStream::open(daemon.connector(), topic).await.unwrap();
    let mut first = Vec::new();
    for _ in &logged {
        first.push(next(&mut stream).await);
    }
    assert_eq!(ids(&first), ids(&logged));

    rename(&daemon, &workspace.id, "live").await;
    assert_eq!(renamed_to(&next(&mut stream).await), "live");

    daemon.restart().await;
    rename(&daemon, &workspace.id, "while away").await;
    let event = next_event(&mut stream).await;
    assert!(matches!(event, LogEvent::Disconnected), "{event:?}");
    let event = next_event(&mut stream).await;
    let LogEvent::Entry(entry) = &event else {
        panic!("expected the rename: {event:?}");
    };
    assert_eq!(renamed_to(entry), "while away");

    rename(&daemon, &workspace.id, "after").await;
    assert_eq!(renamed_to(&next(&mut stream).await), "after");
}
