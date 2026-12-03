use super::*;
use crate::agent_ends::{EndingSignal, Load, SessionEnd, SignalTarget};

fn signal(signal: EndingSignal) -> EndCause {
    EndCause::Signal(SessionEnd {
        signal,
        reached: SignalTarget::Wrapper,
    })
}

fn disk() -> EndCause {
    EndCause::DiskSpace {
        path: "/".into(),
        free_bytes: 1 << 30,
        stop_gib: 2,
        resume_gib: 5,
    }
}

/// Each cause with the sleep it puts an agent in and the stop it leaves one
/// in while its space's work is open.
fn mapped() -> Vec<(EndCause, SleepReason, StopCause)> {
    use SleepReason as Sleep;
    use StopCause as Stop;
    let pressure = EndCause::Pressure { load: Load::Cpu };
    let unrecorded = EndCause::Unrecorded {
        cause: Box::new(pressure.clone()),
    };
    let refused = EndCause::Refused {
        error: "unknown execution".into(),
    };
    let rerun = EndCause::JobRerun {
        cause: Box::new(EndCause::UserStop),
    };
    vec![
        (EndCause::IdleSleep, Sleep::SleptIdle, Stop::UserStop),
        (EndCause::MakingRoom, Sleep::MakingRoom, Stop::UserStop),
        (EndCause::Blocked, Sleep::SleptBlocked, Stop::UserStop),
        (EndCause::RateLimited, Sleep::TurnRetry, Stop::UserStop),
        (EndCause::TurnRetry, Sleep::TurnRetry, Stop::UserStop),
        (pressure, Sleep::Protection, Stop::UserStop),
        (disk(), Sleep::Protection, Stop::UserStop),
        (EndCause::Restart, Sleep::Protection, Stop::RestartFailed),
        (unrecorded, Sleep::Protection, Stop::UserStop),
        (EndCause::UserStop, Sleep::OutsideSignal, Stop::UserStop),
        (
            EndCause::RestoreCancelled,
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (EndCause::Moving, Sleep::OutsideSignal, Stop::MovedAway),
        (EndCause::TakenOver, Sleep::OutsideSignal, Stop::MovedAway),
        (EndCause::Repair, Sleep::OutsideSignal, Stop::UserStop),
        (EndCause::Conversion, Sleep::OutsideSignal, Stop::UserStop),
        (EndCause::Handoff, Sleep::OutsideSignal, Stop::UserStop),
        (EndCause::Removal, Sleep::OutsideSignal, Stop::SpaceRemoved),
        (EndCause::Shutdown, Sleep::Shutdown, Stop::UserStop),
        (EndCause::DaemonStop, Sleep::Shutdown, Stop::UserStop),
        (EndCause::WalkedAway, Sleep::Shutdown, Stop::UserStop),
        (EndCause::MachineSleep, Sleep::Shutdown, Stop::UserStop),
        (EndCause::MachinePause, Sleep::Shutdown, Stop::UserStop),
        (EndCause::MachineDown, Sleep::Shutdown, Stop::Lost),
        (
            signal(EndingSignal::Hangup),
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (
            signal(EndingSignal::Terminate),
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (
            signal(EndingSignal::Kill),
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (EndCause::OomKill, Sleep::Protection, Stop::UserStop),
        (refused, Sleep::OutsideSignal, Stop::UserStop),
        (
            EndCause::RecoveryDisabled,
            Sleep::OutsideSignal,
            Stop::WorkDone,
        ),
        (
            EndCause::RestoreFailed {
                error: "no session".into(),
            },
            Sleep::OutsideSignal,
            Stop::RestartFailed,
        ),
        (EndCause::WorkDone, Sleep::OutsideSignal, Stop::WorkDone),
        (
            EndCause::RestartsElsewhere,
            Sleep::OutsideSignal,
            Stop::RestartFailed,
        ),
        (EndCause::DemoStop, Sleep::OutsideSignal, Stop::UserStop),
        (
            EndCause::DemoReplaced { name: "web".into() },
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (
            EndCause::JobRunFinished,
            Sleep::OutsideSignal,
            Stop::UserStop,
        ),
        (EndCause::JobUntaken, Sleep::OutsideSignal, Stop::UserStop),
        (rerun, Sleep::OutsideSignal, Stop::UserStop),
        (EndCause::Unknown, Sleep::OutsideSignal, Stop::OwnExit),
    ]
}

#[test]
fn each_cause_maps_onto_the_specs_sleep_reason() {
    for (cause, sleep, _) in mapped() {
        assert_eq!(SleepReason::of(&cause), sleep, "{cause:?}");
    }
}

#[test]
fn each_cause_maps_onto_the_specs_stop_cause() {
    for (cause, _, stop) in mapped() {
        assert_eq!(StopCause::of(Some(&cause), false), stop, "{cause:?}");
    }
}

#[test]
fn an_agent_that_exited_on_its_own_stopped_by_its_own_exit() {
    assert_eq!(StopCause::of(None, false), StopCause::OwnExit);
}

/// A sleep's cause leaves the agent stopped once its restore is cancelled:
/// by a stop while the work is open, and by `shoal done` once it is done.
#[test]
fn a_sleeps_cause_reads_as_what_cancelled_its_restore() {
    for cause in [
        EndCause::Pressure { load: Load::Memory },
        EndCause::OomKill,
        signal(EndingSignal::Kill),
    ] {
        assert_eq!(
            StopCause::of(Some(&cause), false),
            StopCause::UserStop,
            "{cause:?}"
        );
        assert_eq!(
            StopCause::of(Some(&cause), true),
            StopCause::WorkDone,
            "{cause:?}"
        );
    }
    let removal = EndCause::Removal;
    assert_eq!(StopCause::of(Some(&removal), true), StopCause::SpaceRemoved);
}
