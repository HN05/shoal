use shoal_store::test_support::{migrated, queue, seeds};

use super::*;

/// Record a launch `id` in `state`, whose start carries an environment.
fn launch(db: &Write<'_>, id: &str, state: QueueState) {
    let entry = seeds::QueueEntry::new(id, QueueKind::Launch, state);
    seeds::queue_entry(db, &entry).unwrap();
}

/// What marking `id` starting left of its row: when it was seen, and its base.
fn marks(db: &Write<'_>, id: &str) -> (Option<UnixTime>, Option<String>) {
    queue::entry(db, id, |row| {
        Ok((row.get("seen_at")?, row.get("base_branch")?))
    })
    .unwrap()
}

#[test]
fn a_waiting_launch_starts_on_its_base() {
    let mut db = migrated().unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    launch(&db, "a", QueueState::Queued);
    let now = UnixTime::now();
    let start = mark_entry_starting(&db, "a".into(), now, Some("base".into())).unwrap();
    assert_eq!(start.map(|start| start.id), Some("a".into()));
    assert_eq!(marks(&db, "a"), (Some(now), Some("base".to_owned())));
}

#[test]
fn a_launch_another_pass_started_gives_no_start_and_keeps_its_marks() {
    let mut db = migrated().unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    launch(&db, "a", QueueState::Starting);
    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), Some("base".into()));
    assert!(start.unwrap().is_none());
    assert_eq!(marks(&db, "a"), (None, None));
}

#[test]
fn a_launch_that_left_the_queue_gives_no_start() {
    let mut db = migrated().unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), None);
    assert!(start.unwrap().is_none());
}
