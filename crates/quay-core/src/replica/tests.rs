use shoal_protocol::subscriptions::{
    Update,
    records::{Record, RecordKey, RecordKind},
};

use super::{Replica, ReplicaBatch, Source, Stale};
use crate::fixtures::{at, space, workspace};

fn key(id: &str) -> RecordKey {
    RecordKey {
        kind: RecordKind::Space,
        id: id.to_owned(),
    }
}

fn snapshot(source: &Source, records: Vec<Record>, seconds: i64) -> ReplicaBatch {
    let update = Update::Snapshot {
        records,
        resynced: true,
    };
    ReplicaBatch::of_update(source.clone(), update, at(seconds))
}

fn ids(replica: &Replica) -> Vec<String> {
    replica
        .spaces()
        .map(|record| record.space.id.to_string())
        .collect()
}

#[test]
fn a_snapshot_replaces_only_its_own_sources_records() {
    let (local, hub) = (Source::local(), Source::new("hub"));
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    replica.apply(&snapshot(&hub, vec![space(workspace("b", 2, "b", 0))], 10));
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("c", 3, "c", 0))],
        20,
    ));
    assert_eq!(ids(&replica), ["b", "c"]);
}

#[test]
fn changes_and_removals_apply_to_one_record() {
    let local = Source::local();
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    let changed = Update::Changed(Box::new(space(workspace("b", 2, "b", 0))));
    replica.apply(&ReplicaBatch::of_update(local.clone(), changed, at(11)));
    let removed = Update::Removed(key("a"));
    replica.apply(&ReplicaBatch::of_update(local.clone(), removed, at(12)));
    assert_eq!(ids(&replica), ["b"]);
    assert_eq!(
        replica.source_state(&local).unwrap().last_current,
        Some(at(12))
    );
}

#[test]
fn a_lost_sources_records_stay_stale_since_they_were_last_current() {
    let local = Source::local();
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    assert_eq!(replica.stale(&key("a")), None);
    let state = replica.source_state(&local).unwrap();
    replica.apply(&ReplicaBatch::of_loss(local.clone(), state));
    assert_eq!(ids(&replica), ["a"]);
    assert_eq!(
        replica.stale(&key("a")),
        Some(Stale {
            last_current: Some(at(10))
        })
    );
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        30,
    ));
    assert_eq!(replica.stale(&key("a")), None);
}

#[test]
fn stored_contents_stay_stale_until_their_source_reports() {
    let local = Source::local();
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    let restored = Replica::from_contents(replica.contents());
    assert_eq!(ids(&restored), ["a"]);
    assert_eq!(
        restored.stale(&key("a")),
        Some(Stale {
            last_current: Some(at(10))
        })
    );
}

#[test]
fn a_removal_or_snapshot_keeps_another_sources_copy_of_the_record() {
    let (local, hub) = (Source::local(), Source::new("hub"));
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    replica.apply(&snapshot(&hub, vec![space(workspace("a", 1, "a", 0))], 10));
    let removed = Update::Removed(key("a"));
    replica.apply(&ReplicaBatch::of_update(local.clone(), removed, at(11)));
    assert_eq!(ids(&replica), ["a"]);
    replica.apply(&snapshot(&local, Vec::new(), 12));
    assert_eq!(ids(&replica), ["a"]);
    replica.apply(&snapshot(&hub, Vec::new(), 12));
    assert_eq!(ids(&replica), Vec::<String>::new());
}

#[test]
fn a_record_two_sources_report_shows_once() {
    let (local, hub) = (Source::local(), Source::new("hub"));
    let mut replica = Replica::default();
    replica.apply(&snapshot(
        &local,
        vec![space(workspace("a", 1, "a", 0))],
        10,
    ));
    replica.apply(&snapshot(&hub, vec![space(workspace("a", 1, "a", 0))], 10));
    assert_eq!(ids(&replica), ["a"]);
}

#[test]
fn a_record_shows_a_reachable_sources_copy_once_another_source_is_lost() {
    let (local, hub) = (Source::local(), Source::new("hub"));
    let mut replica = Replica::default();
    for source in [&local, &hub] {
        replica.apply(&snapshot(
            source,
            vec![space(workspace("a", 1, "a", 0))],
            10,
        ));
    }
    let lost = replica.source_state(&hub).unwrap();
    replica.apply(&ReplicaBatch::of_loss(hub, lost));
    assert_eq!(replica.stale(&key("a")), None);
}
