use super::{AfterFailure, after_failure};
use crate::state::QueueKind;
use shoal_protocol::protocol::ErrorCode;

#[test]
fn a_restore_that_found_the_hub_out_of_reach_waits_for_it() {
    let unreachable = Some(&ErrorCode::MachineUnreachable);
    assert_eq!(
        after_failure(QueueKind::Restore, unreachable),
        AfterFailure::AwaitHub
    );
}

#[test]
fn a_restore_that_failed_otherwise_ends() {
    for code in [None, Some(&ErrorCode::OperationFailed)] {
        assert_eq!(
            after_failure(QueueKind::Restore, code),
            AfterFailure::End,
            "{code:?}"
        );
    }
}

#[test]
fn a_launch_that_found_the_hub_out_of_reach_ends() {
    let unreachable = Some(&ErrorCode::MachineUnreachable);
    assert_eq!(
        after_failure(QueueKind::Launch, unreachable),
        AfterFailure::End
    );
}
