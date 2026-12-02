use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;

/// Record execution `id` in `state`.
fn recorded(db: &Write<'_>, id: &str, state: ExecutionState) {
    seeds::bare_execution(db, id, &"space".into(), state).unwrap();
}

/// The state execution `id` holds; none once it is forgotten.
fn state(db: &rusqlite::Connection, id: &str) -> Option<ExecutionState> {
    shoal_store::find_execution(db, &id.into())
        .unwrap()
        .map(|execution| execution.state)
}

#[test]
fn a_reattaching_wrapper_marks_its_unknown_execution_running() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    recorded(&db, "a", ExecutionState::Unknown);
    mark_running(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Running));
}

#[test]
fn a_wrapper_that_reconnects_to_the_same_daemon_finds_its_execution_running() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    mark_running(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Running));
}

#[test]
fn a_wrapper_cannot_reattach_to_a_forgotten_execution() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    let refused = mark_running(&db, &"a".into()).unwrap_err().to_string();
    assert!(refused.contains("missing"), "{refused}");
}

#[test]
fn an_unverified_end_leaves_its_execution_unknown() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}

#[test]
fn an_unverified_end_of_an_execution_already_unknown_changes_nothing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    recorded(&db, "a", ExecutionState::Unknown);
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}

#[test]
fn an_unverified_end_of_a_forgotten_execution_records_nothing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), None);
}

#[test]
fn an_interrupted_daemon_leaves_every_running_execution_unknown() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    recorded(&db, "b", ExecutionState::Unknown);
    interrupt_running(&db).unwrap();
    assert_eq!(
        [state(&db, "a"), state(&db, "b")],
        [Some(ExecutionState::Unknown); 2]
    );
}
