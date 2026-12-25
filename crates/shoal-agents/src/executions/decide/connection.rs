use shoal_protocol::agent_ends::EndCause;

use super::stops::AskedStop;
use crate::control::{Pause, ProtectionExt as _};
use crate::executions::{ExecutionKind, StopRequest};
use crate::model::Protection;
use crate::protocol::ScopeMemory;
use crate::queue::Grant;
use crate::saved_agents::pauses::Halt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Execution {
    pub kind: ExecutionKind,
    pub agent: bool,
    pub recover: bool,
    pub reattach: bool,
    pub hears_restore_waits: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub phase: Phase,
    pub ending: Ending,
}

impl Connection {
    pub fn registered() -> Self {
        Self {
            phase: Phase::Starting,
            ending: Ending::default(),
        }
    }

    /// A `waiting` wrapper waits to restore its agent, whose wait
    /// [`super::Event::ReattachedWaiting`] continues.
    pub fn reattached(stopping: Option<StopRequest>, agent: bool, waiting: bool) -> Self {
        // A wrapper that reports its exit at once still ends for the stop the
        // previous daemon asked, or for one it saved its agent for that no
        // request records.
        let prior = (stopping.as_ref()).map_or(AskedStop::None, |request| {
            AskedStop::of(request.saves(agent))
        });
        let phase = match waiting {
            true => Phase::Stopping(Stop {
                asked: prior,
                prior: true,
                halt: None,
                recovering: true,
            }),
            false => Phase::Running { prior: Some(prior) },
        };
        let ending = Ending {
            started: true,
            stop_cause: stopping.map(|request| request.cause),
            ..Ending::default()
        };
        Self { phase, ending }
    }

    /// A wrapper reattaches only once its child runs, or while it waits to
    /// restore its agent.
    pub fn holds_updates(&self) -> bool {
        match &self.phase {
            Phase::Starting => true,
            Phase::Stopping(stop) => stop.recovering,
            _ => false,
        }
    }

    /// The wrapper's end before the restored child started failed that restore.
    pub fn resuming(&self) -> bool {
        self.ending.resuming.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ending {
    pub started: bool,
    /// The wrapper paused on this connection, which took over the handoff its
    /// stop saved.
    pub handoff_claimed: bool,
    pub stop_cause: Option<EndCause>,
    /// Only the restored child's start ends the resume: a stop or refusal
    /// before it leaves the restore failed.
    pub resuming: Option<Resuming>,
    /// Set when Shoal cancelled the restore on its own.
    pub restore_cancelled: Option<EndCause>,
    pub memory: ReportedMemory,
}

/// A pause reports the run it stopped, a run restored after it reports its own,
/// and the end reports the last run's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportedMemory(Option<ScopeMemory>);

impl ReportedMemory {
    pub fn paused(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported;
    }

    pub fn started(&mut self) {
        self.0 = None;
    }

    pub fn finished(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported.or(self.0);
    }

    pub fn last(self) -> Option<ScopeMemory> {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Lasts until the wrapper reports its child: after it registered, or once
    /// the daemon resumed its stopped agent here.
    Starting,
    /// `prior` is the stop the previous daemon asked of a reattached wrapper,
    /// which this connection has not asked again, until the daemon restores its
    /// agent here.
    Running {
        prior: Option<AskedStop>,
    },
    Stopping(Stop),
    Saving,
    Paused,
    Waiting(Wait),
}

impl Phase {
    pub fn listens(&self) -> Listen {
        match self {
            Self::Running { .. } => Listen {
                stops: true,
                ..Listen::WRAPPER
            },
            Self::Waiting(wait) => Listen {
                stops: true,
                recovery_policy: wait.follows_recovery_policy(),
                ..Listen::WRAPPER
            },
            Self::Starting | Self::Stopping(_) | Self::Saving | Self::Paused => Listen::WRAPPER,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listen {
    pub wrapper: bool,
    pub stops: bool,
    pub recovery_policy: bool,
}

impl Listen {
    const WRAPPER: Self = Self {
        wrapper: true,
        stops: false,
        recovery_policy: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resuming {
    /// The daemon claimed the record the agent restores from, which keeps
    /// permission changes out until it starts.
    pub restored_record: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub asked: AskedStop,
    /// The wrapper reattached, so it may have saved its agent before this
    /// connection: for the stop the previous daemon asked, for one no request
    /// records, such as a restart's, or as its session ended.
    pub prior: bool,
    pub halt: Option<Halt>,
    pub recovering: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wait {
    Restart(RestartStep),
    Recovery(Recovery),
}

impl Wait {
    fn follows_recovery_policy(&self) -> bool {
        match self {
            Self::Restart(_) => false,
            Self::Recovery(recovery) => recovery.protection.follows_overload_recovery(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartStep {
    Proving,
    Surviving,
    Settling,
    Resuming,
    HandingOver,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    pub protection: Protection,
    pub step: RecoveryStep,
    pub setback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStep {
    Proving,
    CheckingDone(Pause),
    Queueing(Pause),
    Surviving,
    Admitting,
    /// Checks again whether a done assignment cancels the admitted restore.
    Rechecking(Grant),
    Resuming,
    SetBack,
}
