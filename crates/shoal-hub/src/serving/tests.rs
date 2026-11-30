use shoal_protocol::protocol::{DaemonMethod, Method, Operation};

use super::answers_forwarded;

#[test]
fn another_machine_reads_this_ones_slow_record() {
    let read = Method::Operation(Operation::Daemon(DaemonMethod::SlowUnits {
        since: None,
        machine: None,
    }));

    assert!(answers_forwarded(&read).is_ok());
}

#[test]
fn administration_of_this_daemon_stays_on_its_own_machine() {
    let status = Method::Operation(Operation::Daemon(DaemonMethod::Status));

    assert!(answers_forwarded(&status).is_err());
}
