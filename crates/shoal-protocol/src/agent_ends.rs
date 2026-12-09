//! What ended an execution's run: why Shoal stopped an agent or a command,
//! or what else ended its session. Every record and message of a stop
//! carries it, and lists, status and `shoal log` show it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;
use std::fmt;
use std::path::PathBuf;

/// What ended an agent's or a command's run.
/// `docs/design/agent-lifecycle.md` says which causes leave an agent asleep
/// and which leave it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EndCause {
    /// Shoal put it to sleep, idle while the user was away.
    IdleSleep,
    /// Shoal put it to sleep, idle, to make room for queued work.
    MakingRoom,
    /// Its turn ended while its space was blocked.
    Blocked,
    /// A rate or usage limit ended its turn, which Shoal retries once the
    /// limit resets.
    RateLimited,
    /// Another API error ended its turn, which Shoal retries.
    TurnRetry,
    /// Load protection.
    Pressure {
        load: Load,
    },
    /// Free disk space fell below `stop_gib` at `path`, which had
    /// `free_bytes` left; the agent restores once it reaches `resume_gib`.
    DiskSpace {
        path: PathBuf,
        free_bytes: u64,
        stop_gib: u64,
        resume_gib: u64,
    },
    /// `shoal restart`, whose wrapper restores the agent once its processes
    /// stop.
    Restart,
    /// Protection stopped it for `cause`, which the store could not record,
    /// so it waits for `shoal resume`.
    Unrecorded {
        cause: Box<EndCause>,
    },
    UserStop,
    /// `shoal queue cancel` cancelled the restore its wrapper waited for.
    RestoreCancelled,
    /// Its space moves to another machine.
    Moving,
    /// Another machine took its space over.
    TakenOver,
    /// Shoal repairs its workspace.
    Repair,
    /// Its chat became a workspace.
    Conversion,
    /// Another agent tool takes its space's work over.
    Handoff,
    /// Its space was removed.
    Removal,
    /// The system shut down.
    Shutdown,
    /// The Shoal daemon stopped.
    DaemonStop,
    /// The user walked away from the machine under `keep_awake = "handover"`.
    WalkedAway,
    /// The machine went to sleep under `keep_awake = "handover"`.
    MachineSleep,
    /// The user paused the machine.
    MachinePause,
    /// Its machine crashed, lost power or never woke from a suspend.
    MachineDown,
    /// Its wrapper ended without reporting how its agent stopped.
    Unreported,
    /// A signal Shoal did not send ended its session.
    Signal(SessionEnd),
    /// The kernel's OOM killer killed the agent.
    OomKill,
    /// The daemon refused its wrapper, for `error`.
    Refused {
        error: String,
    },
    /// `[machine.overload.recovery]` was turned off while its wrapper waited
    /// to restore it.
    RecoveryDisabled,
    /// Its restore failed, for `error`.
    RestoreFailed {
        error: String,
    },
    /// Its space's work is done, which cancels the restore its wrapper
    /// waited for.
    WorkDone,
    /// `shoal restart` starts it again in a new wrapper.
    RestartsElsewhere,
    /// `shoal demo stop`.
    DemoStop,
    /// Another start of the demo `name` replaces it.
    DemoReplaced {
        name: String,
    },
    /// The run of its CI job finished on the forge.
    JobRunFinished,
    /// Another runner took its CI job, or none will.
    JobUntaken,
    /// Shoal ended its CI job for `cause`, to rerun it.
    JobRerun {
        cause: Box<EndCause>,
    },
    /// Its stop recorded no cause, as one a wrapper of an earlier release
    /// saved.
    Unknown,
}

states!(
    /// What load protection stopped an agent for.
    Load {
        Memory => "memory",
        /// Only an earlier release stops work for CPU; its stops stay
        /// recorded until a migration rewrites them.
        Cpu => "cpu",
    }
);

impl Load {
    /// Why protection stops work for it.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Memory => "critical memory pressure",
            Self::Cpu => "sustained CPU overload",
        }
    }
}

/// A signal that ended an agent's session, and what received it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionEnd {
    pub signal: EndingSignal,
    pub reached: SignalTarget,
}

states!(
    /// A signal that ends an agent's session.
    EndingSignal {
        Hangup => "SIGHUP",
        Terminate => "SIGTERM",
        Kill => "SIGKILL",
    }
);

states!(
    /// What a signal that ended an agent's session reached first: its
    /// wrapper, which saved the agent before stopping it, or the agent alone.
    SignalTarget {
        Wrapper => "wrapper",
        Agent => "agent",
    }
);

/// What wakes an agent Shoal put to sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Nothing blocks its space, or an alert arrives for it.
    Unblocked,
    /// The limit resets and Shoal retries its turn.
    LimitReset,
    TurnRetry,
    /// An update arrives for an agent stopped between turns, which has
    /// nothing to do until then.
    Update,
    /// The processes of a restarted agent stop.
    ProcessesStop,
    /// Healthy readings of system load.
    HealthyLoad,
    /// Free disk space reaches this many GiB.
    DiskSpace(u64),
    /// Its turn in the agent queue, and nothing else.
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
    /// The cause of a stop the signal that `end`ed the agent's session made:
    /// the OOM killer's for a SIGKILL while its scope counted `oom_kills`.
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
            Self::Pressure { load } => f.write_str(load.describe()),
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
