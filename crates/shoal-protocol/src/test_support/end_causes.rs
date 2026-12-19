use crate::agent_ends::{EndCause, EndingSignal, Load, SessionEnd, SignalTarget};

pub fn samples() -> Vec<EndCause> {
    let signal = |signal, reached| EndCause::Signal(SessionEnd { signal, reached });
    vec![
        EndCause::IdleSleep,
        EndCause::MakingRoom,
        EndCause::Blocked,
        EndCause::RateLimited,
        EndCause::TurnRetry,
        EndCause::Pressure {
            load: Load::Memory,
            reading: None,
        },
        EndCause::Pressure {
            load: Load::Cpu,
            reading: None,
        },
        EndCause::DiskSpace {
            path: "/home".into(),
            free_bytes: 1 << 30,
            stop_gib: 2,
            resume_gib: 5,
        },
        EndCause::Restart,
        EndCause::Unrecorded {
            cause: Box::new(EndCause::Pressure {
                load: Load::Memory,
                reading: None,
            }),
        },
        EndCause::UserStop,
        EndCause::RestoreCancelled,
        EndCause::Moving,
        EndCause::TakenOver,
        EndCause::Repair,
        EndCause::Conversion,
        EndCause::Handoff,
        EndCause::Removal,
        EndCause::Shutdown,
        EndCause::DaemonStop,
        EndCause::WalkedAway,
        EndCause::MachineSleep,
        EndCause::MachinePause,
        EndCause::MachineDown,
        EndCause::Unreported,
        signal(EndingSignal::Hangup, SignalTarget::Wrapper),
        signal(EndingSignal::Terminate, SignalTarget::Agent),
        signal(EndingSignal::Kill, SignalTarget::Agent),
        EndCause::OomKill,
        EndCause::Refused {
            error: "execution run-1 is unknown".into(),
        },
        EndCause::RecoveryDisabled,
        EndCause::RestoreFailed {
            error: "the session is gone".into(),
        },
        EndCause::WorkDone,
        EndCause::RestartsElsewhere,
        EndCause::DemoStop,
        EndCause::DemoReplaced { name: "web".into() },
        EndCause::JobRunFinished,
        EndCause::JobUntaken,
        EndCause::JobRerun {
            cause: Box::new(EndCause::UserStop),
        },
        EndCause::Unknown,
        EndCause::Pressure {
            load: Load::Memory,
            reading: Some(super::pressure::IN_USE),
        },
        EndCause::Pressure {
            load: Load::Memory,
            reading: Some(super::pressure::FULL_STALL),
        },
        EndCause::Pressure {
            load: Load::Memory,
            reading: Some(crate::pressure::PressureReading::CriticalLevel),
        },
        EndCause::PlaceClosed,
    ]
}
