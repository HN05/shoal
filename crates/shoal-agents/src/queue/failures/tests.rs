use shoal_store::test_support::{migrated_with, seeds};

use super::*;

/// Record a launch `a` waiting in a chat, returning the chat.
fn waiting_in_chat(db: &Write<'_>) -> SpaceId {
    let chat = shoal_protocol::test_support::chat("talk", None, "talk", "/root".as_ref());
    seeds::chat(db, &chat).unwrap();
    let entry = crate::queue::store::seeds::QueueEntry {
        space: Some(chat.id.clone()),
        ..crate::queue::store::seeds::QueueEntry::new("a", QueueKind::Launch, QueueState::Queued)
    };
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
    chat.id
}

fn state(db: &Write<'_>, id: &str) -> Option<QueueState> {
    crate::queue::store::seeds::entry(db, id, |row| row.get("state")).ok()
}

/// A move recorded after the pass read the queue keeps the launch it
/// found unadmittable waiting.
#[test]
fn a_launch_whose_space_a_move_took_since_the_pass_keeps_waiting() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    let chat = waiting_in_chat(&db);
    seeds::moving(&db, &chat).unwrap();

    let (failed, _) = end_waiting(&db, &"a".into(), "never").unwrap();

    assert!(failed.is_none());
    assert_eq!(state(&db, "a"), Some(QueueState::Queued));
}

#[test]
fn a_waiting_launch_that_never_starts_leaves_the_queue_as_failed() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write(&mut db).unwrap();
    let chat = waiting_in_chat(&db);

    let (failed, _) = end_waiting(&db, &"a".into(), "never").unwrap();

    assert_eq!(failed.map(|failed| failed.space), Some(Some(chat)));
    assert_eq!(state(&db, "a"), None);
}
