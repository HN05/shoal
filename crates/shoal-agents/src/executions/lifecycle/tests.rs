use shoal_store::test_support::{migrated_with, seeds, write_with};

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
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Unknown);
    mark_reattached(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Running));
}

#[test]
fn a_wrapper_that_reconnects_to_the_same_daemon_finds_its_execution_running() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    mark_reattached(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Running));
}

#[test]
fn a_wrapper_cannot_reattach_to_a_forgotten_execution() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let refused = mark_reattached(&db, &"a".into()).unwrap_err().to_string();
    assert!(refused.contains("missing"), "{refused}");
}

#[test]
fn an_unverified_end_leaves_its_execution_unknown() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}

#[test]
fn an_unverified_end_of_an_execution_already_unknown_changes_nothing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Unknown);
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}

#[test]
fn an_unverified_end_of_a_forgotten_execution_records_nothing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), None);
}

#[test]
fn an_interrupted_daemon_leaves_every_connected_execution_unknown() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    for state in ExecutionState::ALL {
        recorded(&db, state.as_str(), *state);
    }
    interrupt_connected(&db).unwrap();
    for id in ExecutionState::ALL {
        assert_eq!(
            state(&db, id.as_str()),
            Some(ExecutionState::Unknown),
            "{id}"
        );
    }
}

#[test]
fn a_stop_records_its_request_with_the_stopping_phase() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    assert!(record_stop(&db, &"a".into(), &StopRequest::manual()).unwrap());
    assert_eq!(state(&db, "a"), Some(ExecutionState::Stopping));
    let request = stop_requests::get(&db.state(), &"a".into());
    assert_eq!(request, Some(StopRequest::manual()));
}

#[test]
fn a_later_stop_of_a_stopping_execution_replaces_its_request() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    record_stop(&db, &"a".into(), &StopRequest::manual()).unwrap();
    assert!(record_stop(&db, &"a".into(), &StopRequest::repair()).unwrap());
    let request = stop_requests::get(&db.state(), &"a".into());
    assert_eq!(request, Some(StopRequest::repair()));
}

#[test]
fn a_stop_of_an_exited_execution_waits_for_its_end_without_a_request() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Verifying);
    assert!(record_stop(&db, &"a".into(), &StopRequest::manual()).unwrap());
    assert_eq!(state(&db, "a"), Some(ExecutionState::Verifying));
    assert_eq!(stop_requests::get(&db.state(), &"a".into()), None);
}

#[test]
fn a_stop_reaches_no_unknown_or_forgotten_execution() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Unknown);
    assert!(!record_stop(&db, &"a".into(), &StopRequest::manual()).unwrap());
    assert!(!record_stop(&db, &"b".into(), &StopRequest::manual()).unwrap());
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}

#[test]
fn a_wrapper_reattaching_after_a_recorded_stop_resumes_stopping() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    record_stop(&db, &"a".into(), &StopRequest::manual()).unwrap();
    interrupt_connected(&db).unwrap();
    let phase = mark_reattached(&db, &"a".into()).unwrap();
    assert_eq!(phase, ExecutionState::Stopping);
    assert_eq!(state(&db, "a"), Some(ExecutionState::Stopping));
}

#[test]
fn a_reported_exit_moves_through_its_completion_steps() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Stopping);
    for step in [
        ExecutionState::Finished,
        ExecutionState::StoppingSurvivors,
        ExecutionState::Verifying,
    ] {
        record_completion_step(&db, &"a".into(), step).unwrap();
        assert_eq!(state(&db, "a"), Some(step));
    }
}

#[test]
fn a_failed_connection_goes_straight_to_verifying() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Running);
    record_completion_step(&db, &"a".into(), ExecutionState::Verifying).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Verifying));
}

#[test]
fn a_completion_step_never_goes_back() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Verifying);
    let refused = record_completion_step(&db, &"a".into(), ExecutionState::Finished);
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("verifying"), "{refused}");
}

#[test]
fn an_unverified_end_of_a_verifying_execution_leaves_it_unknown() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    recorded(&db, "a", ExecutionState::Verifying);
    mark_unknown(&db, &"a".into()).unwrap();
    assert_eq!(state(&db, "a"), Some(ExecutionState::Unknown));
}
