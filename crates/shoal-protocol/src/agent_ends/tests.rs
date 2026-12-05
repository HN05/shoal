use super::*;
use serde_json::json;

fn signal(signal: EndingSignal) -> EndCause {
    EndCause::Signal(SessionEnd {
        signal,
        reached: SignalTarget::Agent,
    })
}

fn disk() -> EndCause {
    EndCause::DiskSpace {
        path: "/home".into(),
        free_bytes: 3 << 29,
        stop_gib: 2,
        resume_gib: 5,
    }
}

/// The causes records and events keep in the store, as they keep them.
#[test]
fn causes_keep_their_persisted_shape() {
    let unrecorded = EndCause::Unrecorded {
        cause: Box::new(EndCause::Pressure { load: Load::Memory }),
    };
    for (cause, stored) in [
        (
            signal(EndingSignal::Terminate),
            json!({"kind": "signal", "signal": "SIGTERM", "reached": "agent"}),
        ),
        (
            EndCause::Pressure { load: Load::Cpu },
            json!({"kind": "pressure", "load": "cpu"}),
        ),
        (
            disk(),
            json!({"kind": "disk_space", "path": "/home", "free_bytes": 1_610_612_736_u64,
                "stop_gib": 2, "resume_gib": 5}),
        ),
        (
            unrecorded,
            json!({"kind": "unrecorded", "cause": {"kind": "pressure", "load": "memory"}}),
        ),
        (
            EndCause::JobRerun {
                cause: Box::new(EndCause::UserStop),
            },
            json!({"kind": "job_rerun", "cause": {"kind": "user_stop"}}),
        ),
        (EndCause::IdleSleep, json!({"kind": "idle_sleep"})),
    ] {
        assert_eq!(serde_json::to_value(&cause).unwrap(), stored);
        assert_eq!(serde_json::from_value::<EndCause>(stored).unwrap(), cause);
    }
}

/// The text lists, status, the wrapper and `shoal log` show for each cause.
#[test]
fn each_cause_shows_its_text() {
    let unrecorded = EndCause::Unrecorded {
        cause: Box::new(EndCause::Pressure { load: Load::Memory }),
    };
    let refused = EndCause::Refused {
        error: "execution run-1 is unknown".into(),
    };
    let rerun = EndCause::JobRerun {
        cause: Box::new(EndCause::MachinePause),
    };
    for (cause, text) in [
        (EndCause::IdleSleep, "idle while the user is away"),
        (EndCause::MakingRoom, "making room for queued work"),
        (EndCause::Blocked, "its space is blocked"),
        (EndCause::RateLimited, "its rate or usage limit is reached"),
        (
            EndCause::TurnRetry,
            "its last turn failed with an API error",
        ),
        (
            EndCause::Pressure { load: Load::Memory },
            "critical memory pressure",
        ),
        (
            EndCause::Pressure { load: Load::Cpu },
            "sustained CPU overload",
        ),
        (
            disk(),
            "free disk space is below 2 GiB at /home (1.5 GiB free); all running agents stopped",
        ),
        (EndCause::Restart, "restarted by shoal restart"),
        (
            unrecorded,
            "critical memory pressure; its stop could not be recorded",
        ),
        (EndCause::UserStop, "stopped by shoal stop"),
        (
            EndCause::RestoreCancelled,
            "its restore was cancelled with shoal queue cancel",
        ),
        (EndCause::Moving, "its space moves to another machine"),
        (EndCause::TakenOver, "another machine took its space over"),
        (EndCause::Repair, "stopped to repair the workspace"),
        (EndCause::Conversion, "its chat became a workspace"),
        (
            EndCause::Handoff,
            "another agent tool takes its space's work over",
        ),
        (EndCause::Removal, "the workspace is being removed"),
        (EndCause::Shutdown, "the system is shutting down"),
        (EndCause::DaemonStop, "the Shoal daemon is stopping"),
        (
            EndCause::WalkedAway,
            "the user walked away from this machine",
        ),
        (EndCause::MachineSleep, "this machine is going to sleep"),
        (EndCause::MachinePause, "the user paused this machine"),
        (EndCause::MachineDown, "its machine went down"),
        (signal(EndingSignal::Hangup), "its terminal closed"),
        (
            signal(EndingSignal::Terminate),
            "its session was terminated",
        ),
        (signal(EndingSignal::Kill), "it was killed"),
        (EndCause::OomKill, "the OOM killer ended it"),
        (refused, "execution run-1 is unknown"),
        (
            EndCause::RecoveryDisabled,
            "automatic recovery was disabled",
        ),
        (
            EndCause::RestoreFailed {
                error: "the session is gone".into(),
            },
            "the session is gone",
        ),
        (EndCause::WorkDone, "the assignment is done"),
        (
            EndCause::RestartsElsewhere,
            "the agent restarts in a new terminal",
        ),
        (EndCause::DemoStop, "stopped by shoal demo stop"),
        (
            EndCause::DemoReplaced { name: "web".into() },
            "replaced by another start of demo web",
        ),
        (
            EndCause::JobRunFinished,
            "its CI job's run finished on the forge",
        ),
        (
            EndCause::JobUntaken,
            "another runner took its CI job, or none will",
        ),
        (rerun, "the user paused this machine, to rerun its CI job"),
        (EndCause::Unknown, "its session ended"),
    ] {
        assert_eq!(cause.to_string(), text, "{cause:?}");
    }
}

/// What wakes an agent each cause put to sleep, mid-turn with healthy
/// readings on.
#[test]
fn each_cause_names_what_wakes_its_agent() {
    for (cause, wakes) in [
        (
            EndCause::Blocked,
            "nothing blocks its space or an alert arrives for it",
        ),
        (
            EndCause::RateLimited,
            "the limit resets and Shoal retries its turn",
        ),
        (EndCause::TurnRetry, "Shoal retries its turn"),
        (EndCause::Restart, "its processes stop"),
        (
            EndCause::Pressure { load: Load::Memory },
            "system load is healthy",
        ),
        (disk(), "free disk space reaches 5 GiB"),
        (EndCause::OomKill, "the agent queue starts it"),
        (EndCause::Unknown, "the agent queue starts it"),
    ] {
        assert_eq!(cause.wakes(false, true).to_string(), wakes, "{cause:?}");
    }
}

/// An agent stopped between turns has nothing to do until an update, unless
/// its cause waits for something of its own.
#[test]
fn an_agent_stopped_between_turns_wakes_on_an_update() {
    for (cause, wakes) in [
        (EndCause::IdleSleep, Wake::Update),
        (EndCause::Pressure { load: Load::Cpu }, Wake::Update),
        (disk(), Wake::Update),
        (EndCause::Blocked, Wake::Unblocked),
        (EndCause::TurnRetry, Wake::TurnRetry),
    ] {
        assert_eq!(cause.wakes(true, true), wakes, "{cause:?}");
    }
}

/// Load's stop waits for healthy readings only while recovery takes them.
#[test]
fn a_load_stop_waits_for_the_queue_without_readings() {
    let cause = EndCause::Pressure { load: Load::Memory };
    assert_eq!(cause.wakes(false, false), Wake::Queue);
}

/// A SIGKILL is the OOM killer's only once the agent's scope counted a kill.
#[test]
fn a_kill_is_the_oom_killers_once_its_scope_counted_one() {
    let end = |signal| SessionEnd {
        signal,
        reached: SignalTarget::Agent,
    };
    let kill = end(EndingSignal::Kill);
    assert_eq!(EndCause::ended(kill, 1), EndCause::OomKill);
    assert_eq!(EndCause::ended(kill, 0), EndCause::Signal(kill));
    let terminate = end(EndingSignal::Terminate);
    assert_eq!(EndCause::ended(terminate, 1), EndCause::Signal(terminate));
}
