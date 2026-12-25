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

#[derive(Debug)]
pub enum Event {
    Started(StartedChild),
    Paused(PauseReport),
    Finished {
        code: i32,
        error: Option<String>,
        memory: Option<ScopeMemory>,
    },
    ChildExited,
    /// It continues from the installed binary.
    Register {
        origin: Option<Box<shoal_terminal::sessions::Origin>>,
    },
    Wake,
    CommandStopped {
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    },
    /// The session it waited in ended, which leaves the restore to the agent
    /// queue, started with `environment`.
    WaitEnded {
        environment: BTreeMap<String, String>,
    },
    Disconnected {
        error: String,
    },
    Tokens(Tokens),

    StopAsked,
    RecoveryDisabled,
    ReattachedWaiting(EarlierPause),
    Granted {
        tokens: u32,
    },

    Acknowledged(Result<(), String>),
    ChildReleased(Result<(), String>),
    Reregistered(Result<Box<ExecutionPlan>, String>),
    CommandKept(Result<(), String>),
    RestoreLeft(Restorer),
    AgentSaved(Result<Restorer, String>),
    Proven(Result<Pause, Failure>),
    DoneChecked(Result<bool, Failure>),
    Queued(Result<(), Failure>),
    Elapsed,
    Admitted(Result<Grant, Failure>),
    Settled(Result<Settled, Failure>),
    /// `None` when a stop cancelled the restore first.
    Resumed(Result<Option<Resumed>, Failure>),
    HandedOver(Result<(), Failure>),
    Woken {
        settled: bool,
    },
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedChild {
    pub account: Option<shoal_protocol::usage::Account>,
    pub child: Option<Identity>,
    pub group_id: u32,
    pub restored: bool,
    /// Their saved agents and commands go as the child's start is recorded.
    pub restored_from: Vec<ExecutionId>,
    pub reports_status: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PauseReport {
    pub memory: Option<ScopeMemory>,
    pub ended: Option<Ending>,
    /// A restore the agent queue starts runs with these variables of the
    /// agent's terminal host.
    pub environment: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarlierPause {
    Recorded,
    /// The previous daemon went before it heard the pause, which only its stop
    /// saved.
    Unheard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: String,
    /// A full disk or exhausted memory, which a protection stop's restore
    /// outlives by trying again.
    pub waits_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub in_place: bool,
    pub change: Option<PermissionChange>,
}

/// `narrowing` replaces the one the agent ran with, from a permission change
/// made while it waited. The daemon claims the record it restores from, so such
/// changes stay out until the restored agent starts.
#[derive(Debug, Clone)]
pub struct Resumed {
    pub ports: Vec<PortReservation>,
    pub narrowing: Option<PermissionsConfig>,
    pub saved: Option<Box<LastSession>>,
}
