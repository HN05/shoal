use shoal_store::test_support::{migrated_with, seeds};

use super::*;

/// Record a launch `id` in `state`, whose start carries an environment.
fn launch(db: &Write<'_>, id: &str, state: QueueState) {
    let entry = crate::queue::store::seeds::QueueEntry::new(id, QueueKind::Launch, state);
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
}

/// What marking `id` starting left of its row: when it was seen, and its base.
fn marks(db: &Write<'_>, id: &str) -> (Option<UnixTime>, Option<String>) {
    crate::queue::store::seeds::entry(db, id, |row| {
        let record = crate::queue::store::record::of(row)?;
        Ok((record.seen_at, record.base_branch))
    })
    .unwrap()
}

#[test]
fn a_waiting_launch_starts_on_its_base() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    launch(&db, "a", QueueState::Queued);
    let now = UnixTime::now();
    let start = mark_entry_starting(&db, "a".into(), now, Some("base".into())).unwrap();
    assert_eq!(start.map(|start| start.id), Some("a".into()));
    assert_eq!(marks(&db, "a"), (Some(now), Some("base".to_owned())));
}

#[test]
fn a_launch_another_pass_started_gives_no_start_and_keeps_its_marks() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    launch(&db, "a", QueueState::Starting);
    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), Some("base".into()));
    assert!(start.unwrap().is_none());
    assert_eq!(marks(&db, "a"), (None, None));
}

#[test]
fn a_launch_that_left_the_queue_gives_no_start() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), None);
    assert!(start.unwrap().is_none());
}

/// Record a launch `a` waiting in a chat, which a move then takes,
/// returning the chat.
fn launch_in_moving_chat(db: &Write<'_>) -> SpaceId {
    let chat = shoal_protocol::test_support::chat("talk", None, "talk", "/root".as_ref());
    seeds::chat(db, &chat).unwrap();
    let entry = crate::queue::store::seeds::QueueEntry {
        space: Some(chat.id.clone()),
        ..crate::queue::store::seeds::QueueEntry::new("a", QueueKind::Launch, QueueState::Queued)
    };
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
    seeds::moving(db, &chat.id).unwrap();
    chat.id
}

fn state(db: &Write<'_>, id: &str) -> QueueState {
    crate::queue::store::seeds::entry(db, id, |row| row.get("state")).unwrap()
}

#[test]
fn a_launch_whose_space_a_move_took_since_its_admission_keeps_waiting() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    launch_in_moving_chat(&db);

    let start = mark_entry_starting(&db, "a".into(), UnixTime::now(), None);
    assert!(start.unwrap().is_none());
    assert_eq!(state(&db, "a"), QueueState::Queued);
}

#[test]
fn a_requested_start_of_a_launch_whose_space_a_move_took_is_refused() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    let chat = launch_in_moving_chat(&db);

    let Err(refusal) = mark_requested(&db, "a".into(), Some(&chat), UnixTime::now(), None) else {
        panic!("the start of a moving space's launch went ahead");
    };
    assert_eq!(
        crate::refusal::Reason::of(&refusal),
        Some(crate::refusal::Reason::MoveInProgress)
    );
    assert_eq!(state(&db, "a"), QueueState::Queued);
}

#[test]
fn only_eligible_swap_takes_a_paused_command() {
    const GIB: u64 = 1 << 30;
    assert!(swap_takes(4 * GIB, 6 * GIB));
    assert!(!swap_takes(8 * GIB, 6 * GIB), "too little room");
    assert!(!swap_takes(0, 0), "no eligible swap, and nothing reported");
    assert!(!swap_takes(0, 6 * GIB), "nothing reported yet");
    assert!(!swap_takes(GIB, 0), "no eligible swap");
}
