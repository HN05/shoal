use std::collections::BTreeMap;
use std::time::Duration;

use shoal_protocol::agent_ends::EndCause;

use super::connection::Connection;
use super::events::{Resumed, StartedChild};
use crate::config::permissions::PermissionChange;
use crate::model::Protection;
use crate::protocol::{Control, ScopeMemory};
use crate::queue::Grant;
use crate::saved_agents::pauses::{Ending, Halt};

#[must_use]
#[derive(Debug)]
pub struct Decision {
    pub connection: Connection,
    /// A step that reports a result does so as the next event, before any the
    /// connection reads.
    pub steps: Vec<Step>,
    pub task: Slot<Task>,
    /// For a wake that came while the agent still stopped.
    pub wake: Slot<Duration>,
    pub end: Option<End>,
}

impl Decision {
    pub(super) fn stay(connection: Connection) -> Self {
        Self {
            connection,
            steps: Vec::new(),
            task: Slot::Keep,
            wake: Slot::Keep,
            end: None,
        }
    }

    pub(super) fn then(mut self, step: Step) -> Self {
        self.steps.push(step);
        self
    }

    pub(super) fn send(self, control: Control) -> Self {
        self.then(Step::Send(control))
    }

    pub(super) fn waiting_on(mut self, task: Task) -> Self {
        self.task = Slot::Set(task);
        self
    }

    pub(super) fn cleared(mut self) -> Self {
        self.task = Slot::Clear;
        self.wake = Slot::Clear;
        self
    }

    pub(super) fn ending(mut self, end: End) -> Self {
        self.end = Some(end);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot<T> {
    Keep,
    Set(T),
    Clear,
}

#[derive(Debug)]
pub enum Step {
    Send(Control),
    Tell(Control),
    Resume(Resumed),
    ReportStatus,
    ReportTokens(shoal_protocol::runs::Tokens),
    Hold(Hold),
    /// Lets go of the update hold once the start is acknowledged. Reports
    /// [`super::Event::Acknowledged`].
    AcknowledgeStart {
        child: StartedChild,
        resumed_here: bool,
        restored_record: bool,
    },
    /// Reports [`super::Event::ChildReleased`].
    ReleaseChild,
    /// Reports [`super::Event::Reregistered`].
    RegisterAgain {
        origin: Option<Box<shoal_terminal::sessions::Origin>>,
    },
    /// Reports [`super::Event::CommandKept`].
    KeepCommand {
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    },
    /// Reports [`super::Event::RestoreLeft`].
    LeaveRestoreToQueue {
        environment: BTreeMap<String, String>,
    },
    /// `ended` names the signal that ended the agent's session, else `cause`
    /// the stop the daemon sent.
    RecordPause {
        memory: Option<ScopeMemory>,
        ended: Option<Ending>,
        cause: Option<EndCause>,
    },
    /// Reports [`super::Event::AgentSaved`].
    SaveAgent {
        halt: Halt,
        environment: BTreeMap<String, String>,
    },
    /// For a protection stop that the wrapper does not restore.
    StopSurvivors,
    /// Reports [`super::Event::Proven`].
    Prove {
        patience: Duration,
    },
    NotifyRestoreWaits {
        issue: String,
    },
    RestartWaits {
        issue: String,
    },
    Checkpoint,
    /// Reports [`super::Event::DoneChecked`].
    DoneCancels {
        protection: Protection,
    },
    /// Reports [`super::Event::Queued`].
    QueueRestore,
    /// Reports [`super::Event::Settled`].
    Settle,
    /// Reports [`super::Event::Resumed`].
    ResumeRestarted {
        change: Option<PermissionChange>,
    },
    /// Reports [`super::Event::Resumed`].
    ResumeAdmitted {
        grant: Grant,
        protection: Protection,
    },
    /// Reports [`super::Event::HandedOver`].
    HandOver {
        change: Option<PermissionChange>,
    },
    FailRestart {
        reason: String,
    },
    RecordInteraction,
    /// Reports [`super::Event::Woken`].
    WakeRestore,
    Log(String),
}

impl Step {
    pub(super) fn sends_control(&self) -> bool {
        matches!(
            self,
            Self::Send(_) | Self::Tell(_) | Self::Resume(_) | Self::AcknowledgeStart { .. }
        )
    }
}

/// A wrapper outlives a daemon update only once its child runs or while it
/// waits for its restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Take,
    TryTake,
    Release,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// Reports [`super::Event::Elapsed`].
    Sleep(Duration),
    /// Reports [`super::Event::Admitted`].
    Admit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Finished { exit: Exit, stopped: bool },
    Detached,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: i32,
    pub error: Option<String>,
}
