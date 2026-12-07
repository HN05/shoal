//! Where a connected execution stands, which each decision returns anew.
use shoal_protocol::agent_ends::EndCause;

use super::stops::AskedStop;
use crate::control::{Pause, ProtectionExt as _};
use crate::executions::{ExecutionKind, StopRequest};
use crate::model::Protection;
use crate::protocol::ScopeMemory;
use crate::queue::Grant;
use crate::saved_agents::pauses::Halt;

/// What a connected execution is, as its wrapper connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Execution {
    pub kind: ExecutionKind,
    /// It runs a tracked agent.
    pub agent: bool,
    /// Its agent restores on its own once protection stopped it.
    pub recover: bool,
    /// Its wrapper keeps its command running when the daemon shuts down.
    pub reattach: bool,
    /// Its wrapper reads [`crate::protocol::Control::RestoreWaits`].
    pub hears_restore_waits: bool,
}

/// Where a connected execution stands: its phase, and what its end reports
/// of how it went.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub phase: Phase,
    pub ending: Ending,
}

impl Connection {
    /// A wrapper that registered, whose child has not started.
    pub fn registered() -> Self {
        Self {
            phase: Phase::Starting,
            ending: Ending::default(),
        }
    }

    /// A wrapper that reattached after a daemon restart, whose agent, when
    /// it runs one, the previous daemon asked to stop for `stopping`: one
    /// whose child runs, or one that waits to restore its agent, whose wait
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

    /// Whether the connection holds back a daemon update as it connects: a
    /// wrapper reattaches only once its child runs, or while it waits to
    /// restore its agent.
    pub fn holds_updates(&self) -> bool {
        match &self.phase {
            Phase::Starting => true,
            Phase::Stopping(stop) => stop.recovering,
            _ => false,
        }
    }

    /// Whether the daemon resumed the agent here and its restored child
    /// has not started, so the wrapper's end failed that restore.
    pub fn resuming(&self) -> bool {
        self.ending.resuming.is_some()
    }
}

/// What the execution's end reports of how it went.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ending {
    /// The wrapper reported a running child.
    pub started: bool,
    /// The wrapper paused on this connection, which took over the handoff
    /// its stop saved.
    pub handoff_claimed: bool,
    /// What the stop the daemon sent last names as its cause.
    pub stop_cause: Option<EndCause>,
    /// The daemon resumed the stopped agent here, and only the restored
    /// child's start ends that resume: a stop or refusal before it leaves
    /// the restore failed.
    pub resuming: Option<Resuming>,
    /// Why Shoal cancelled on its own the automatic restore the wrapper
    /// waited for, which the agent's exit alert reports.
    pub restore_cancelled: Option<EndCause>,
    pub memory: ReportedMemory,
}

/// What the scope of an execution's run recorded of its memory, as the
/// wrapper reports it: a pause reports the run it stopped, a run restored
/// after it reports its own, and the end reports the last run's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReportedMemory(Option<ScopeMemory>);

impl ReportedMemory {
    /// The run a pause stopped recorded `reported`.
    pub fn paused(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported;
    }

    /// A run started, which reports its own, so a paused run's goes with
    /// its pause.
    pub fn started(&mut self) {
        self.0 = None;
    }

    /// The command finished, reporting `reported` for its last run, or
    /// nothing after its pause reported it.
    pub fn finished(&mut self, reported: Option<ScopeMemory>) {
        self.0 = reported.or(self.0);
    }

    /// What the last run recorded, for the execution's end.
    pub fn last(self) -> Option<ScopeMemory> {
        self.0
    }
}

/// How far a connected execution got.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Until the wrapper reports its child: after it registered, or once
    /// the daemon resumed its stopped agent here.
    Starting,
    /// Its child runs. A reattached wrapper's carries the stop the previous
    /// daemon asked of it, which this connection has not asked again, until
    /// the daemon restores its agent here.
    Running { prior: Option<AskedStop> },
    /// The daemon asked the wrapper to stop, or refused its request.
    Stopping(Stop),
    /// The wrapper paused, and the daemon saves its agent.
    Saving,
    /// The wrapper paused, leaving its agent's restore to the agent queue
    /// or the user, and finishes.
    Paused,
    /// The wrapper waits to restore its agent.
    Waiting(Wait),
}

impl Phase {
    /// What the connection listens to in this phase, besides the effects
    /// it waits on.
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

/// What a connection listens to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listen {
    /// The wrapper's events.
    pub wrapper: bool,
    /// The daemon's stops of the execution.
    pub stops: bool,
    /// A reload that disables overload recovery.
    pub recovery_policy: bool,
}

impl Listen {
    const WRAPPER: Self = Self {
        wrapper: true,
        stops: false,
        recovery_policy: false,
    };
}

/// A resume of the stopped agent in its own wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resuming {
    /// The daemon claimed the record the agent restores from, which keeps
    /// permission changes out until it starts.
    pub restored_record: bool,
}

/// A stop the daemon sent the wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub asked: AskedStop,
    /// The wrapper reattached, so it may have saved its agent before this
    /// connection: for the stop the previous daemon asked, for one no
    /// request records, such as a restart's, or as its session ended.
    pub prior: bool,
    /// What the stop saves of the agent it pauses.
    pub halt: Option<Halt>,
    /// The wrapper restores its agent once it paused.
    pub recovering: bool,
}

/// The wait of a wrapper for its agent's restore.
#[derive(Debug, Clone, PartialEq)]
pub enum Wait {
    /// `shoal restart` stopped the agent, which restores once its
    /// processes are proven stopped, here or in a new wrapper.
    Restart(RestartStep),
    /// Protection stopped the agent, which the agent queue restores.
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

/// How far a restart's wait got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartStep {
    /// Proving the agent's processes stopped, which nothing interrupts.
    Proving,
    /// Waiting for the processes that survived to stop.
    Surviving,
    /// Settling how the restart starts the agent.
    Settling,
    /// Resuming the agent in place.
    Resuming,
    /// Handing the agent to a new wrapper.
    HandingOver,
}

/// How far a protection stop's restore got.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    pub protection: Protection,
    pub step: RecoveryStep,
    /// The last setback the restore waited out, which it logged.
    pub setback: Option<String>,
}

/// A step of a protection stop's restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStep {
    /// Proving the agent's processes stopped, which nothing interrupts.
    Proving,
    /// Whether a done assignment cancels the restore, after the proof.
    CheckingDone(Pause),
    /// Taking a place in the agent queue, after the proof.
    Queueing(Pause),
    /// Waiting for the processes that survived to stop.
    Surviving,
    /// Waiting for the agent queue to admit the restore.
    Admitting,
    /// Whether a done assignment cancels the admitted restore.
    Rechecking(Grant),
    /// Resuming the admitted agent.
    Resuming,
    /// Waiting to try again after a setback.
    SetBack,
}
