//! What a decision returns: where the connection stands next, the steps the
//! connection runs in order, what it waits on beside its events, and how
//! the connection ends.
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

/// What an event does.
#[must_use]
#[derive(Debug)]
pub struct Decision {
    pub connection: Connection,
    /// What the connection does, in order. A step that reports a result
    /// does so as the next event, before any the connection reads.
    pub steps: Vec<Step>,
    /// What the connection waits on beside its events.
    pub task: Slot<Task>,
    /// When a wake the agent's stop held back tries again.
    pub wake: Slot<Duration>,
    /// How the connection ends, after its steps.
    pub end: Option<End>,
}

impl Decision {
    /// Stand at `connection`, doing nothing.
    pub(super) fn stay(connection: Connection) -> Self {
        Self {
            connection,
            steps: Vec::new(),
            task: Slot::Keep,
            wake: Slot::Keep,
            end: None,
        }
    }

    /// Then do `step`.
    pub(super) fn then(mut self, step: Step) -> Self {
        self.steps.push(step);
        self
    }

    /// Then send the wrapper `control`.
    pub(super) fn send(self, control: Control) -> Self {
        self.then(Step::Send(control))
    }

    /// Wait on `task` beside the events.
    pub(super) fn waiting_on(mut self, task: Task) -> Self {
        self.task = Slot::Set(task);
        self
    }

    /// Wait on nothing beside the events.
    pub(super) fn cleared(mut self) -> Self {
        self.task = Slot::Clear;
        self.wake = Slot::Clear;
        self
    }

    /// End the connection as `end`.
    pub(super) fn ending(mut self, end: End) -> Self {
        self.end = Some(end);
        self
    }
}

/// What a decision does to something the connection keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot<T> {
    Keep,
    Set(T),
    Clear,
}

/// A step of a connection.
#[derive(Debug)]
pub enum Step {
    /// Send the wrapper `control`.
    Send(Control),
    /// Send the wrapper `control`, whose loss the wrapper's events report.
    Tell(Control),
    /// Resume the waiting agent in its wrapper, which then runs under the
    /// narrowing the resume gives.
    Resume(Resumed),
    /// The wrapper's terminal reads the space's status reports.
    ReportStatus,
    /// Tell admission what the CI job's jobserver holds.
    ReportTokens(shoal_protocol::runs::Tokens),
    /// Change what holds back a daemon update.
    Hold(Hold),
    /// Record the started `child` and acknowledge it, letting go of the
    /// update hold once it is acknowledged. Reports
    /// [`super::Event::Acknowledged`].
    AcknowledgeStart {
        child: StartedChild,
        /// The daemon resumed the stopped agent the child restores.
        resumed_here: bool,
        /// The daemon claimed the record the child restores from.
        restored_record: bool,
    },
    /// Release the exited child. Reports [`super::Event::ChildReleased`].
    ReleaseChild,
    /// Plan the wrapper's registration again from `origin`. Reports
    /// [`super::Event::Reregistered`].
    RegisterAgain {
        origin: Option<Box<shoal_terminal::sessions::Origin>>,
    },
    /// Keep the stopped command for `shoal resume`. Reports
    /// [`super::Event::CommandKept`].
    KeepCommand {
        argv: Vec<String>,
        report: shoal_ids::report_ids::ReportId,
    },
    /// Leave the waiting restore to the agent queue. Reports
    /// [`super::Event::RestoreLeft`].
    LeaveRestoreToQueue {
        environment: BTreeMap<String, String>,
    },
    /// Record that the agent stopped, as its wrapper's pause reported:
    /// `ended` names the signal that ended its session, else `cause` the
    /// stop the daemon sent.
    RecordPause {
        memory: Option<ScopeMemory>,
        ended: Option<Ending>,
        cause: Option<EndCause>,
    },
    /// Save the paused agent for what `halt` paused it for. Reports
    /// [`super::Event::AgentSaved`].
    SaveAgent {
        halt: Halt,
        environment: BTreeMap<String, String>,
    },
    /// Stop what the agent left running, for a protection stop that the
    /// wrapper does not restore.
    StopSurvivors,
    /// Check that the agent's processes stopped, probing for `patience`.
    /// Reports [`super::Event::Proven`].
    Prove { patience: Duration },
    /// Tell the user, and a restart's requests, what keeps the restore
    /// waiting.
    NotifyRestoreWaits { issue: String },
    /// Tell a restart's requests what keeps the restore waiting now.
    RestartWaits { issue: String },
    /// Checkpoint the workspace once every process the agent left stopped.
    Checkpoint,
    /// Whether the done assignment cancels the restore after `protection`.
    /// Reports [`super::Event::DoneChecked`].
    DoneCancels { protection: Protection },
    /// Take a place in the agent queue. Reports [`super::Event::Queued`].
    QueueRestore,
    /// Settle how the restart starts the agent. Reports
    /// [`super::Event::Settled`].
    Settle,
    /// Give the restarted agent the restart's `change` and resume it.
    /// Reports [`super::Event::Resumed`].
    ResumeRestarted { change: Option<PermissionChange> },
    /// Resume the agent the agent queue admitted for `grant`, after the
    /// `protection` stop its wait holds. Reports [`super::Event::Resumed`].
    ResumeAdmitted {
        grant: Grant,
        protection: Protection,
    },
    /// Hand the restarted agent to a new wrapper, with the restart's
    /// `change`. Reports [`super::Event::HandedOver`].
    HandOver { change: Option<PermissionChange> },
    /// End the restart, which failed for `reason`.
    FailRestart { reason: String },
    /// Count a key on the waiting agent's sleep screen as the user's.
    RecordInteraction,
    /// Start the restore the user woke. Reports [`super::Event::Woken`].
    WakeRestore,
    /// Log `message`.
    Log(String),
}

impl Step {
    /// Whether running the step sends the wrapper a control.
    pub(super) fn sends_control(&self) -> bool {
        matches!(
            self,
            Self::Send(_) | Self::Tell(_) | Self::Resume(_) | Self::AcknowledgeStart { .. }
        )
    }
}

/// A change of what holds back a daemon update, which a wrapper outlives
/// only once its child runs or while it waits for its restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Hold it, waiting for an update under way.
    Take,
    /// Hold it unless an update is under way.
    TryTake,
    /// Let it go.
    Release,
}

/// What a connection waits on beside its events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// Wait that long. Reports [`super::Event::Elapsed`].
    Sleep(Duration),
    /// Wait for the agent queue to admit the restore. Reports
    /// [`super::Event::Admitted`].
    Admit,
}

/// How a connection ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The wrapper reported its exit, which ends its agent for a stop when
    /// `stopped`.
    Finished { exit: Exit, stopped: bool },
    /// The daemon shuts down and the wrapper will reattach.
    Detached,
    /// The connection failed.
    Failed(String),
}

/// The end of an execution its wrapper reported: the exit code, and the
/// wrapper's own failure when that ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub code: i32,
    pub error: Option<String>,
}
