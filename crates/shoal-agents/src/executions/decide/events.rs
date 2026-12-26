//! What reaches a connected execution: its wrapper's events, the daemon's,
//! and the results of the effects its decisions started.
use std::collections::BTreeMap;

use shoal_ids::execution_ids::ExecutionId;

use shoal_protocol::executions::Restorer;
use shoal_protocol::runs::Tokens;

use crate::config::permissions::{PermissionChange, PermissionsConfig};
use crate::control::Pause;
use crate::execution::recovery::LastSession;
use crate::model::{ExecutionPlan, PortReservation};
use crate::process::identity::Identity;
use crate::protocol::{ExecutionEvent, ScopeMemory};
use crate::queue::Grant;
use crate::saved_agents::pauses::Ending;

/// An event of a connected execution.
#[derive(Debug)]
pub enum Event {
    // The wrapper's.
    /// It started its child.
    Started(StartedChild),
    /// It paused its agent, saving it as stopped.
    Paused(PauseReport),
    /// Its command finished, with its exit, or its own failure.
    Finished {
        code: i32,
        error: Option<String>,
        memory: Option<ScopeMemory>,
    },
    /// Its child exited, and it starts another once the daemon releases it.
    ChildExited,
    /// It continues from the installed binary, and registers again from the
    /// place it runs in.
    Register {
        origin: Option<Box<shoal_terminal::sessions::Origin>>,
    },
    /// The user woke the agent whose restore it waits for.
    Wake,
    /// A pause stopped the command `argv`, which `shoal resume` reports.
    CommandStopped {
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    },
    /// The session it waited in ended, which leaves the restore to the agent
    /// queue, started with `environment`.
    WaitEnded {
        environment: BTreeMap<String, String>,
    },
    /// Its connection ended, for `error`.
    Disconnected { error: String },
    /// Its CI job's jobserver holds `tokens`.
    Tokens(Tokens),

    // The daemon's.
    /// The daemon asks the execution to stop, for what its records say.
    StopAsked,
    /// A reload disabled overload recovery.
    RecoveryDisabled,
    /// The wrapper reattached waiting for its agent's restore, whose pause
    /// the previous daemon saved, having heard it or not.
    ReattachedWaiting(EarlierPause),
    /// Admission granted its CI job `tokens`.
    Granted { tokens: u32 },

    // The results of effects.
    /// The start of the child was recorded and acknowledged, or not.
    Acknowledged(Result<(), String>),
    /// The exited child was released, or its release refused.
    ChildReleased(Result<(), String>),
    /// The wrapper's new plan, or why it may not register again.
    Reregistered(Result<Box<ExecutionPlan>, String>),
    /// The stopped command was kept for `shoal resume`, or not.
    CommandKept(Result<(), String>),
    /// The waiting restore was left to the agent queue, with what restores
    /// it now.
    RestoreLeft(Restorer),
    /// The paused agent was saved, with what restores it.
    AgentSaved(Result<Restorer, String>),
    /// What the check of the paused agent's processes concluded.
    Proven(Result<Pause, Failure>),
    /// Whether a done assignment cancels the restore.
    DoneChecked(Result<bool, Failure>),
    /// The restore took its place in the agent queue.
    Queued(Result<(), Failure>),
    /// The time the decision waited for passed.
    Elapsed,
    /// The agent queue admitted the restore.
    Admitted(Result<Grant, Failure>),
    /// How the restart starts the agent.
    Settled(Result<Settled, Failure>),
    /// The agent resumed, or a stop cancelled its restore first.
    Resumed(Result<Option<Resumed>, Failure>),
    /// A new wrapper takes the restarted agent over.
    HandedOver(Result<(), Failure>),
    /// The woken restore started, or `settled` is false while the agent
    /// still stops.
    Woken { settled: bool },
    /// A wake that came while the agent still stopped tries again.
    WakeDue,
}

impl From<ExecutionEvent> for Event {
    fn from(event: ExecutionEvent) -> Self {
        match event {
            ExecutionEvent::Started {
                account,
                child,
                group_id,
                restored,
                restored_from,
                reports_status,
            } => Self::Started(StartedChild {
                account,
                child,
                group_id,
                restored,
                restored_from,
                reports_status,
            }),
            ExecutionEvent::Finished {
                exit_code,
                error,
                memory,
            } => Self::Finished {
                code: exit_code,
                error,
                memory,
            },
            ExecutionEvent::Paused {
                memory,
                ended,
                closed,
                environment,
            } => Self::Paused(PauseReport {
                memory,
                ended: ended.map(|end| Ending { end, closed }),
                environment,
            }),
            ExecutionEvent::WaitEnded { environment } => Self::WaitEnded { environment },
            ExecutionEvent::CommandStopped { argv, report } => {
                Self::CommandStopped { argv, report }
            }
            ExecutionEvent::Wake => Self::Wake,
            ExecutionEvent::ChildExited => Self::ChildExited,
            ExecutionEvent::Register { origin } => Self::Register { origin },
            ExecutionEvent::Tokens(tokens) => Self::Tokens(tokens),
        }
    }
}

/// The child a wrapper reported starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedChild {
    pub account: Option<shoal_protocol::usage::Account>,
    pub child: Option<Identity>,
    pub group_id: u32,
    /// The child restores a saved agent.
    pub restored: bool,
    /// The executions whose saved agents and commands it restores, which
    /// go as its start is recorded.
    pub restored_from: Vec<ExecutionId>,
    /// The terminal it runs in reads the space's status reports.
    pub reports_status: bool,
}

/// What a wrapper's pause reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PauseReport {
    /// What the scope of the paused run recorded of its memory.
    pub memory: Option<ScopeMemory>,
    /// How a signal ended the agent's session, when one paused it rather
    /// than the daemon.
    pub ended: Option<Ending>,
    /// The variables of the agent's terminal host, which a restore the
    /// agent queue starts runs with.
    pub environment: BTreeMap<String, String>,
}

/// What the previous daemon kept of the pause of a wrapper that reattached
/// waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarlierPause {
    /// It recorded the pause as it saved the agent.
    Recorded,
    /// It went before it heard the pause, which only its stop saved.
    Unheard,
}

/// An effect's failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: String,
    /// It comes from what a protection stop's restore waits out, a full
    /// disk or exhausted memory, which the restore outlives by trying
    /// again.
    pub waits_out: bool,
}

/// How a restart starts its agent again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    /// Through the wrapper that waits, rather than a new one.
    pub in_place: bool,
    /// What the restart changes of the agent's permissions.
    pub change: Option<PermissionChange>,
}

/// A resume of the waiting agent: the workspace's ports, the narrowing its
/// saved record gives it in place of the one it ran with, from a permission
/// change made while it waited, and the record it restores from, which the
/// daemon claims, so such changes stay out until the restored agent starts.
#[derive(Debug, Clone)]
pub struct Resumed {
    pub ports: Vec<PortReservation>,
    pub narrowing: Option<PermissionsConfig>,
    pub saved: Option<Box<LastSession>>,
}
