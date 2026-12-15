use super::*;
use crate::model::Protection;
use shoal_daemon_base::stops::{Save, StopRequest};
use shoal_protocol::agent_ends::EndCause;

fn critical() -> Protection {
    Protection {
        cause: EndCause::DiskSpace {
            path: "/state".into(),
            free_bytes: 0,
            stop_gib: 2,
            resume_gib: 5,
        },
        between_turns: false,
    }
}

#[test]
fn disk_stop_preserves_an_existing_manual_stop() {
    let mut records = Records {
        tracked: Some(None),
        stop: Some(StopRequest::manual()),
        ..Records::default()
    };
    apply_disk_stop(&mut records, critical());
    assert_eq!(records.stop_request(), Some(StopRequest::manual()));
    assert_eq!(records.protection(), None);
}

#[test]
fn disk_stop_protects_an_agent_and_keeps_a_command_for_manual_resume() {
    let mut records = Records {
        tracked: Some(None),
        ..Records::default()
    };
    apply_disk_stop(&mut records, critical());
    assert_eq!(records.protection(), Some(critical()));
    let mut command = Records::default();
    apply_disk_stop(&mut command, critical());
    assert_eq!(
        command.stop_request(),
        Some(StopRequest::requested(critical().cause, Save::Everything))
    );
}

#[test]
fn delayed_protection_delivery_keeps_disk_recovery_until_a_manual_stop() {
    let mut records = Records {
        tracked: Some(None),
        ..Records::default()
    };
    let running = decide::Phase::Running { prior: None };
    assert!(!duplicate_disk_stop(&running, &records));
    apply_disk_stop(&mut records, critical());
    let waiting = decide::Phase::Waiting(decide::Wait::Recovery(decide::Recovery {
        protection: records.protection().unwrap(),
        step: decide::RecoveryStep::Proving,
        setback: None,
    }));
    records.protection = Some(critical());
    assert!(duplicate_disk_stop(&waiting, &records));
    records.stop = Some(StopRequest::manual());
    assert!(!duplicate_disk_stop(&waiting, &records));
}
