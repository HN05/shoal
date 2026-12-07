use serde_json::{Value, json};

use super::*;
use shoal_forge_types::updates::SnapshotState;
use shoal_forge_types::updates::UpdateKind;

/// A snapshot of a PR in `state` whose comments have the fingerprints
/// `comments` holds.
fn snapshot(comments: Value, state: &str) -> Snapshot {
    let record = json!({"kind": "pr", "comments": entries(comments), "checks": {},
        "conflict": null, "errors": {}});
    let state = serde_json::from_value(Value::String(state.into())).unwrap();
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

/// Each fingerprint of `comments` as an entry without an author.
fn entries(comments: Value) -> Value {
    let entries = comments.as_object().into_iter().flatten();
    Value::Object(
        entries
            .map(|(key, fingerprint)| (key.clone(), json!({"fingerprint": fingerprint})))
            .collect(),
    )
}

#[test]
fn new_updates_become_one_delivery_reported_until_acknowledged() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.pending.clear();
    let comments = json!({"discussion:1": "one", "discussion:2": "two"});
    let updates = record.observe(snapshot(comments, "closed"), "pr", UnixTime::EPOCH);
    assert_eq!(
        updates.iter().map(|update| update.kind).collect::<Vec<_>>(),
        [UpdateKind::Comment, UpdateKind::Closed]
    );
    assert!(!updates[0].delivery.is_empty());
    assert!(
        updates
            .iter()
            .all(|update| update.delivery == updates[0].delivery)
    );
    // Until the caller clears them, the pending updates are reported again
    // and the next observation waits.
    let reopened = record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    assert_eq!(reopened, updates);
    assert_eq!(record.snapshot.state(), Some(SnapshotState::Closed));
}

#[test]
fn own_changes_are_not_reported_back() {
    let mut record = WatchRecord::default();
    record.observe(
        snapshot(json!({"discussion:1": "theirs"}), "open"),
        "pr",
        UnixTime::EPOCH,
    );
    record.pending.clear();
    record.adopt_own_change(
        vec!["discussion:2".into()],
        Some(ItemState::Closed),
        &Edited::default(),
    );
    // A poll that read the item before the change keeps the adopted state.
    let stale = snapshot(json!({"discussion:1": "theirs"}), "open");
    assert!(record.observe(stale, "pr", UnixTime::EPOCH).is_empty());
    let own = json!({"discussion:1": "theirs", "discussion:2": "mine"});
    assert!(
        record
            .observe(snapshot(own, "closed"), "pr", UnixTime::EPOCH)
            .is_empty()
    );
    let next = json!({"discussion:1": "theirs", "discussion:2": "mine", "discussion:3": "new"});
    let updates = record.observe(snapshot(next, "closed"), "pr", UnixTime::MAX);
    assert_eq!(
        updates.iter().map(|update| update.kind).collect::<Vec<_>>(),
        [UpdateKind::Comment]
    );
}

#[test]
fn a_start_reports_the_condition_of_an_item_never_read_but_not_its_comments() {
    let mut record = WatchRecord::default();
    let earlier = json!({"discussion:1": "one", "discussion:2": "two"});
    record.start_from(snapshot(earlier, "closed"), "pr", UnixTime::EPOCH);
    assert_eq!(
        record
            .pending
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>(),
        [UpdateKind::Closed]
    );
    record.pending.clear();
    let later = json!({"discussion:1": "one", "discussion:2": "two", "discussion:3": "three"});
    let updates = record.observe(snapshot(later, "closed"), "pr", UnixTime::EPOCH);
    assert!(
        updates[0].message.starts_with("1 new comment;"),
        "{updates:?}"
    );
}

#[test]
fn a_restart_keeps_only_the_queued_updates_of_the_items_condition() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.pending.clear();
    let queued = json!({"discussion:1": "one"});
    let updates = record.observe(snapshot(queued, "closed"), "pr", UnixTime::EPOCH);
    assert_eq!(updates.len(), 2);
    let read = json!({"discussion:1": "one", "discussion:2": "two"});
    record.start_from(snapshot(read, "closed"), "pr", UnixTime::EPOCH);
    // The queued comment goes; the item's closing stays, reported once.
    assert_eq!(
        record
            .pending
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>(),
        [UpdateKind::Closed]
    );
}

#[test]
fn a_restart_reports_a_condition_its_read_first_shows() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.pending.clear();
    record.start_from(snapshot(json!({}), "closed"), "pr", UnixTime::EPOCH);
    assert_eq!(
        record
            .pending
            .iter()
            .map(|update| update.kind)
            .collect::<Vec<_>>(),
        [UpdateKind::Closed]
    );
}

#[test]
fn a_start_takes_the_spaces_own_comment_it_reads_as_seen() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.pending.clear();
    record.adopt_own_change(vec!["discussion:1".into()], None, &Edited::default());
    let read = json!({"discussion:1": "mine"});
    record.start_from(snapshot(read, "open"), "pr", UnixTime::EPOCH);
    // Someone else's edit of it is no longer taken for the space's own.
    let edited = json!({"discussion:1": "theirs"});
    let updates = record.observe(snapshot(edited, "open"), "pr", UnixTime::MAX);
    assert_eq!(
        updates.iter().map(|update| update.kind).collect::<Vec<_>>(),
        [UpdateKind::Comment]
    );
}

#[test]
fn a_start_keeps_the_own_change_its_read_may_predate() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.pending.clear();
    record.adopt_own_change(Vec::new(), Some(ItemState::Closed), &Edited::default());
    // A read that began before the change shows the item still open.
    record.start_from(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    assert!(record.pending.is_empty(), "{:?}", record.pending);
    let closed = snapshot(json!({}), "closed");
    assert!(record.observe(closed, "pr", UnixTime::MAX).is_empty());
}

#[test]
fn a_kept_record_holds_only_what_its_json_does() {
    let mut record = WatchRecord::default();
    record.observe(snapshot(json!({}), "open"), "pr", UnixTime::EPOCH);
    record.observe(
        snapshot(json!({"discussion:1": "one"}), "open"),
        "pr",
        UnixTime::EPOCH,
    );
    record.snapshot.conflict_exact = true;
    record.snapshot.unread = true;
    record.snapshot.limited = Some(crate::transport::limits::RateLimited {
        host: "forge.example".into(),
        limit: None,
        until: UnixTime::EPOCH,
    });
    assert!(!record.pending.is_empty());
    let kept = record.kept();
    assert!(kept.pending.is_empty());
    assert_eq!(kept.snapshot.state(), None);
    assert!(!kept.snapshot.conflict_exact && !kept.snapshot.unread);
    assert!(kept.snapshot.limited.is_none());
    assert_eq!(
        serde_json::to_value(&kept).unwrap(),
        serde_json::to_value(&record).unwrap()
    );
}
