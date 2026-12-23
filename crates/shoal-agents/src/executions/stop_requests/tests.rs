use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::state::ExecutionState;

/// The rows the pin stores: each kind of save, a stop within the
/// hand-overs, one that keeps the agent's place, a stop for each cause and an
/// announced removal's.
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
    requests.push(StopRequest::restorable_removal().announced());
    (requests.iter().enumerate())
        .map(|(at, request)| StoredStopRequest::of(&format!("stop-{at}").into(), request))
        .collect()
}

#[test]
fn a_recorded_stop_request_reads_back_as_it_was_asked() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::bare_execution(&db, "a", &"space".into(), ExecutionState::Running).unwrap();
    for request in [
        StopRequest::manual(),
        StopRequest::repair(),
        StopRequest::restorable_removal(),
        StopRequest::shutdown(EndCause::DaemonStop),
        StopRequest::handoff(),
        StopRequest::removal().announced(),
    ] {
        put(&db, &"a".into(), &request);
        assert_eq!(get(&db.state(), &"a".into()), Some(request));
    }
}

#[test]
fn an_execution_without_a_stop_request_reads_none() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::bare_execution(&db, "a", &"space".into(), ExecutionState::Running).unwrap();
    assert_eq!(get(&db.state(), &"a".into()), None);
}
