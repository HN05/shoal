use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;
use crate::state::ExecutionState;

/// The rows the pin stores: each kind of save, a stop within the
/// hand-overs, one that keeps the agent's place, and a stop for each cause.
pub(super) fn samples() -> Vec<StoredStopRequest> {
    let mut requests = vec![
        StopRequest::manual(),
        StopRequest::repair(),
        StopRequest::restorable_removal(),
        StopRequest::shutdown(EndCause::DaemonStop),
        StopRequest::conversion(),
    ];
    let causes = shoal_protocol::test_support::end_causes::samples();
    requests.extend(
        causes
            .into_iter()
            .map(|cause| StopRequest::requested(cause, Save::Everything)),
    );
    (requests.iter())
        .map(|request| StoredStopRequest::of(request).into_inner())
        .collect()
}

#[test]
fn a_recorded_stop_request_reads_back_as_it_was_asked() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    seeds::bare_execution(&db, "a", &"space".into(), ExecutionState::Running).unwrap();
    for request in [
        StopRequest::manual(),
        StopRequest::repair(),
        StopRequest::restorable_removal(),
        StopRequest::shutdown(EndCause::DaemonStop),
        StopRequest::handoff(),
    ] {
        put(&db, &"a".into(), &request).unwrap();
        assert_eq!(get(&db, &"a".into()).unwrap(), Some(request));
    }
}

#[test]
fn an_execution_without_a_stop_request_reads_none() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write(&mut db).unwrap();
    seeds::bare_execution(&db, "a", &"space".into(), ExecutionState::Running).unwrap();
    assert_eq!(get(&db, &"a".into()).unwrap(), None);
}
