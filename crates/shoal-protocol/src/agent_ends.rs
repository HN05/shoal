use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EndCause {
    IdleSleep,
    MakingRoom,
    Blocked,
    RateLimited,
    TurnRetry,
    Pressure {
        load: Load,
        /// The reading that passed its stop level, none for a CI job's stop.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reading: Option<crate::pressure::PressureReading>,
    },
    DiskSpace {
        path: PathBuf,
        free_bytes: u64,
        stop_gib: u64,
        resume_gib: u64,
    },
    Restart,
    Unrecorded {
        cause: Box<EndCause>,
    },
    UserStop,
    RestoreCancelled,
    Moving,
    TakenOver,
    Repair,
    Conversion,
    Handoff,
    Removal,
    Shutdown,
    DaemonStop,
    WalkedAway,
    MachineSleep,
    MachinePause,
    MachineDown,
    Unreported,
    Signal(SessionEnd),
    /// The user closed the terminal place it ran in, which its host
    /// confirmed after the hangup.
    PlaceClosed,
    OomKill,
    Refused {
        error: String,
    },
    RecoveryDisabled,
    RestoreFailed {
        error: String,
    },
    WorkDone,
    RestartsElsewhere,
    DemoStop,
    DemoReplaced {
        name: String,
    },
    JobRunFinished,
    JobUntaken,
    JobRerun {
        cause: Box<EndCause>,
    },
    /// Its stop recorded no cause, as one a wrapper of an earlier release
    /// saved.
    Unknown,
}

states!(
    Load {
        Memory => "memory",
        /// Only an earlier release stops work for CPU; its stops stay
        /// recorded until a migration rewrites them.
        Cpu => "cpu",
    }
);

impl Load {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Memory => "critical memory pressure",
            Self::Cpu => "sustained CPU overload",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionEnd {
    pub signal: EndingSignal,
    pub reached: SignalTarget,
}

states!(
    EndingSignal {
        Hangup => "SIGHUP",
        Terminate => "SIGTERM",
        Kill => "SIGKILL",
    }
);

states!(
    SignalTarget {
        Wrapper => "wrapper",
        Agent => "agent",
    }
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Unblocked,
    LimitReset,
    TurnRetry,
    Update,
    ProcessesStop,
    HealthyLoad,
    DiskSpace(u64),
    Queue,
}

impl fmt::Display for Wake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unblocked => f.write_str("nothing blocks its space or an alert arrives for it"),
            Self::LimitReset => f.write_str("the limit resets and Shoal retries its turn"),
            Self::TurnRetry => f.write_str("Shoal retries its turn"),
            Self::Update => f.write_str("an update arrives for it"),
            Self::ProcessesStop => f.write_str("its processes stop"),
            Self::HealthyLoad => f.write_str("system load is healthy"),
            Self::DiskSpace(gib) => write!(f, "free disk space reaches {gib} GiB"),
            Self::Queue => f.write_str("the agent queue starts it"),
        }
    }
}

impl EndCause {
    pub fn ended(end: SessionEnd, oom_kills: u64) -> Self {
        match end.signal {
            EndingSignal::Kill if oom_kills > 0 => Self::OomKill,
            _ => Self::Signal(end),
        }
    }

    /// What wakes an agent this put to sleep, which completes "wakes once
    /// …": one stopped `between_turns` has nothing to do until an update,
    /// and one stopped mid-turn for load waits for healthy `readings` while
    /// `[machine.overload.recovery]` takes them.
    pub fn wakes(&self, between_turns: bool, readings: bool) -> Wake {
        match self {
            Self::Blocked => Wake::Unblocked,
            Self::RateLimited => Wake::LimitReset,
            Self::TurnRetry => Wake::TurnRetry,
            _ if between_turns => Wake::Update,
            Self::Restart => Wake::ProcessesStop,
            Self::Pressure { .. } if readings => Wake::HealthyLoad,
            Self::DiskSpace { resume_gib, .. } => Wake::DiskSpace(*resume_gib),
            _ => Wake::Queue,
        }
    }
}

impl fmt::Display for EndCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdleSleep => f.write_str("idle while the user is away"),
            Self::MakingRoom => f.write_str("making room for queued work"),
            Self::Blocked => f.write_str("its space is blocked"),
            Self::RateLimited => f.write_str("its rate or usage limit is reached"),
            Self::TurnRetry => f.write_str("its last turn failed with an API error"),
            Self::Pressure {
                load,
                reading: None,
            } => f.write_str(load.describe()),
            Self::Pressure {
                load,
                reading: Some(reading),
            } => write!(f, "{}: {reading}", load.describe()),
            Self::DiskSpace {
                path,
                free_bytes,
                stop_gib,
                ..
            } => write!(
                f,
                "free disk space is below {stop_gib} GiB at {} ({:.1} GiB free); all running agents stopped",
                path.display(),
                *free_bytes as f64 / f64::from(1 << 30)
            ),
            Self::Restart => f.write_str("restarted by shoal restart"),
            Self::Unrecorded { cause } => write!(f, "{cause}; its stop could not be recorded"),
            Self::UserStop => f.write_str("stopped by shoal stop"),
            Self::RestoreCancelled => {
                f.write_str("its restore was cancelled with shoal queue cancel")
            }
            Self::Moving => f.write_str("its space moves to another machine"),
            Self::TakenOver => f.write_str("another machine took its space over"),
            Self::Repair => f.write_str("stopped to repair the workspace"),
            Self::Conversion => f.write_str("its chat became a workspace"),
            Self::Handoff => f.write_str("another agent tool takes its space's work over"),
            Self::Removal => f.write_str("the workspace is being removed"),
            Self::Shutdown => f.write_str("the system is shutting down"),
            Self::DaemonStop => f.write_str("the Shoal daemon is stopping"),
            Self::WalkedAway => f.write_str("the user walked away from this machine"),
            Self::MachineSleep => f.write_str("this machine is going to sleep"),
            Self::MachinePause => f.write_str("the user paused this machine"),
            Self::MachineDown => f.write_str("its machine went down"),
            Self::Unreported => f.write_str("its wrapper ended without reporting its stop"),
            Self::PlaceClosed => f.write_str("its terminal was closed"),
            Self::Signal(end) => f.write_str(match end.signal {
                EndingSignal::Hangup => "its terminal closed",
                EndingSignal::Terminate => "its session was terminated",
                EndingSignal::Kill => "it was killed",
            }),
            Self::OomKill => f.write_str("the OOM killer ended it"),
            Self::Refused { error } | Self::RestoreFailed { error } => f.write_str(error),
            Self::RecoveryDisabled => f.write_str("automatic recovery was disabled"),
            Self::WorkDone => f.write_str("the assignment is done"),
            Self::RestartsElsewhere => f.write_str("the agent restarts in a new terminal"),
            Self::DemoStop => f.write_str("stopped by shoal demo stop"),
            Self::DemoReplaced { name } => write!(f, "replaced by another start of demo {name}"),
            Self::JobRunFinished => f.write_str("its CI job's run finished on the forge"),
            Self::JobUntaken => f.write_str("another runner took its CI job, or none will"),
            Self::JobRerun { cause } => write!(f, "{cause}, to rerun its CI job"),
            Self::Unknown => f.write_str("its session ended"),
        }
    }
}

#[cfg(test)]
mod tests;
