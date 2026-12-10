use shoal_protocol::{
    keep_awake::KeepAwake,
    protocol::{DaemonMethod, MachineMethod, Method, Operation},
};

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

#[test]
fn this_machine_answers_another_machines_machine_requests() {
    let methods = [
        MachineMethod::PauseMachine { machine: None },
        MachineMethod::UnpauseMachine { machine: None },
        MachineMethod::CaffeinateMachine {
            machine: None,
            level: KeepAwake::Off,
            ends: shoal_protocol::caffeine::CaffeineEnd::NextWake,
        },
        MachineMethod::ReadKeepAwake { machine: None },
        MachineMethod::ListSkills { machine: None },
    ];

    for method in methods {
        let forwarded = Method::Operation(Operation::Machine(method));
        let answered = answers_forwarded(&forwarded);
        assert!(answered.is_ok(), "{forwarded:?} refused: {answered:?}");
    }
}
