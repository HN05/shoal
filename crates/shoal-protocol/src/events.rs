//! The journal of space, file and Shoal events.
use crate::model::{EventCause, SpaceKind};
use crate::space_names::SpaceName;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use std::{fmt, path::PathBuf, str::FromStr};

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::time::UnixTime;

/// An event's ID in the journal, where a replay after it resumes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct EventCursor(i64);

impl EventCursor {
    pub const fn new(id: i64) -> Self {
        Self(id)
    }

    pub const fn id(self) -> i64 {
        self.0
    }

    /// The cursor a replay of this event and those after it starts from.
    pub const fn before(self) -> Self {
        Self(self.0 - 1)
    }

    /// The event a replay from this cursor reads first.
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl fmt::Display for EventCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A nonnegative event ID, as the command line passes a cursor.
impl FromStr for EventCursor {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let id: i64 = text.parse().context("an event cursor is an event ID")?;
        anyhow::ensure!(id >= 0, "an event cursor is nonnegative");
        Ok(Self(id))
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for EventCursor {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for EventCursor {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

states!(EventKind {
    Created => "created",
    Ready => "ready",
    SetupFailed => "setup_failed",
    Completed => "completed",
    /// A recorded completion was withdrawn.
    Undone => "undone",
    /// A removal of the workspace reserved it and began.
    RemovalStarted => "removal_started",
    Removed => "removed",
    /// A removal failed or stopped before it finished, and the workspace
    /// stays.
    Retained => "retained",
    BranchChanged => "branch_changed",
    /// A workspace process marked linked work ready for review.
    ReviewReady => "review_ready",
    /// A ready mark was withdrawn or its item unlinked.
    ReviewCleared => "review_cleared",
    /// The workspace's base workspace was set, cleared, or removed.
    BaseChanged => "base_changed",
    /// A chat opened the workspace, or it returned to the user.
    ParentChanged => "parent_changed",
    /// A workspace link was added.
    Linked => "linked",
    /// A workspace link was removed.
    Unlinked => "unlinked",
    /// The workspace's agent reported a turn state, or its execution ended.
    AgentState => "agent_state",
    /// Shoal changed an issue or PR for the workspace.
    ItemChanged => "item_changed",
    /// An issue or PR changed on its forge.
    ItemActivity => "item_activity",
    /// A demo's command ran for the first time.
    DemoStarted => "demo_started",
    /// A demo that had run ended with its execution.
    DemoStopped => "demo_stopped",
    /// A simulator lease's device booted for the workspace.
    SimulatorAcquired => "simulator_acquired",
    /// A booted simulator lease was released or its device deleted.
    SimulatorReleased => "simulator_released",
    /// The space took a new name.
    Renamed => "renamed",
    /// `shoal restore` reopened the removed workspace, whose events
    /// the reopened one took.
    Restored => "restored",
    /// The space's agent started, or started again after a stop.
    AgentStarted => "agent_started",
    /// Shoal or a stop request stopped the space's agent.
    AgentStopped => "agent_stopped",
    /// The space's agent exited on its own.
    AgentExited => "agent_exited",
    /// The restore of the space's stopped agent failed before the agent
    /// started, as `error` says.
    RestoreFailed => "restore_failed",
    /// A thread numbered in the space was opened.
    ThreadOpened => "thread_opened",
    /// A post came in a thread numbered in the space.
    ThreadPosted => "thread_posted",
    /// A thread numbered in the space went to another holder.
    ThreadForwarded => "thread_forwarded",
    /// A thread numbered in the space was resolved or reopened.
    ThreadResolved => "thread_resolved",
    /// The space asked for an approval.
    ApprovalRequested => "approval_requested",
    /// An approval the space asked for was approved or denied.
    ApprovalDecided => "approval_decided",
    /// The gate allowed, denied or passed on an approval the space asked
    /// for, or failed to decide it, which denied it.
    GateDecided => "gate_decided",
    /// The space's agent sent an alert.
    AlertSent => "alert_sent",
    /// The space's agent changed its status line or plan steps.
    ProgressChanged => "progress_changed",
    /// A blocker was recorded on the space or one of its steps.
    BlockerAdded => "blocker_added",
    /// A blocker was removed, by request or with the space's completion.
    BlockerRemoved => "blocker_removed",
    /// What a blocker names cleared, which removed it.
    BlockerCleared => "blocker_cleared",
    /// A space was created below the space, which `child` names.
    ChildCreated => "child_created",
    /// A space below the space was removed.
    ChildRemoved => "child_removed",
    /// The space was absorbed into the space `absorb` names.
    Absorbed => "absorbed",
    /// The space absorbed the space `absorb` names, taking over what it
    /// lists.
    AbsorbedSpace => "absorbed_space",
    /// The chat became a workspace, or the workspace a chat, as its
    /// `space_kind` says, with the fields of the kind it became; or, with
    /// `handoff`, another agent tool took the space's work over.
    Converted => "converted",
    /// The workspace's CI job ended other than as its run said: Shoal
    /// ended it, or the kernel's OOM killer killed processes of it, as its
    /// `reason` says.
    JobEnded => "job_ended",
    /// A `shoal run` command in the workspace ended, with the most memory
    /// it held.
    CommandRan => "command_ran",
    /// No CI run of the default branch started for the merge commit of a
    /// PR the space watched merge within the time Shoal looked for one.
    NoMergeRuns => "no_merge_runs",
    /// Shoal cancelled the waiting and running CI runs at a PR's head
    /// once it reported that head conflicting with the PR's base.
    CiCancelled => "ci_cancelled",
});

states!(
    /// What happened to a file attached to a workspace or chat.
    FileEventKind {
        Added => "file_added",
        /// Its record and Shoal's copy went, by whatever deleted them.
        Removed => "file_removed",
    }
);

states!(
    /// What happened to Shoal itself, which belongs to no space.
    ShoalEventKind {
        /// The daemon started, at the release `version` names.
        DaemonStarted => "daemon_started",
        /// The daemon stopped, ending the work it ran; `error` says why when
        /// it failed.
        DaemonStopped => "daemon_stopped",
        /// The daemon stopped for the next one to take over its running
        /// work, as `shoal daemon restart` and an update ask.
        DaemonRestarted => "daemon_restarted",
        /// The daemon reread the global config; `error` says why it kept the
        /// settings it had.
        ConfigReloaded => "config_reloaded",
        /// Automatic cleanup removed the spaces `removed` names since it last
        /// ran, or failed in a new way, as `error` says.
        CleanupRan => "cleanup_ran",
    }
);

/// An event of a space, a workspace or a chat.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EventDetails {
    pub space_id: SpaceId,
    /// The worktree the space had when it recorded the event, which its
    /// JSON names in `space_kind`.
    #[serde(flatten, with = "event_worktree")]
    #[schemars(with = "event_worktree::Tagged<EventWorktree>")]
    pub worktree: Option<EventWorktree>,
    /// Null for a chat without a repository.
    pub repository_id: Option<RepositoryId>,
    pub name: SpaceName,
    pub cause: Option<EventCause>,
    pub error: Option<String>,
    #[serde(flatten)]
    pub event: SpaceEvent,
}

impl EventDetails {
    pub fn kind(&self) -> EventKind {
        self.event.kind()
    }

    /// The kind of the space that recorded it.
    pub fn space_kind(&self) -> SpaceKind {
        SpaceKind::of(self.worktree.is_some())
    }

    /// A workspace's branch; none for a chat and a detached HEAD.
    pub fn branch(&self) -> Option<&BranchName> {
        self.worktree.as_ref()?.branch.as_ref()
    }
}

/// What happened to a space, with what only that kind of event records.
/// Its `kind` is the [`EventKind`] of the same name.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpaceEvent {
    Created {
        /// The ref a workspace started from, such as `refs/heads/main`;
        /// null for one at a commit and for a chat.
        base_ref: Option<String>,
        base_workspace: Option<crate::model::WorkspaceRef>,
        parent: Option<crate::model::SpaceRef>,
    },
    Ready,
    SetupFailed,
    Completed,
    Undone,
    RemovalStarted,
    Removed,
    Retained,
    BranchChanged,
    ReviewReady {
        review: ReviewEvent,
    },
    ReviewCleared {
        review: ReviewEvent,
    },
    BaseChanged {
        base_workspace: Option<crate::model::WorkspaceRef>,
    },
    ParentChanged {
        parent: Option<crate::model::SpaceRef>,
    },
    Linked {
        link: Box<LinkEvent>,
    },
    Unlinked {
        link: Box<LinkEvent>,
    },
    AgentState {
        agent_state: AgentStateEvent,
    },
    ItemChanged {
        item: Box<ItemEvent>,
    },
    ItemActivity {
        item_activity: Box<ItemActivityEvent>,
    },
    DemoStarted {
        demo: DemoEvent,
    },
    DemoStopped {
        demo: DemoEvent,
    },
    SimulatorAcquired {
        simulator: Box<SimulatorEvent>,
    },
    SimulatorReleased {
        simulator: Box<SimulatorEvent>,
    },
    Renamed,
    Restored,
    AgentStarted {
        agent: Box<AgentEvent>,
    },
    AgentStopped {
        agent: Box<AgentEvent>,
    },
    AgentExited {
        agent: Box<AgentEvent>,
    },
    RestoreFailed {
        agent: Box<AgentEvent>,
    },
    ThreadOpened {
        thread: Box<ThreadEvent>,
    },
    ThreadPosted {
        thread: Box<ThreadEvent>,
    },
    ThreadForwarded {
        thread: Box<ThreadEvent>,
    },
    ThreadResolved {
        thread: Box<ThreadEvent>,
    },
    ApprovalRequested {
        approval: Box<ApprovalEvent>,
    },
    ApprovalDecided {
        approval: Box<ApprovalEvent>,
    },
    GateDecided {
        gate: Box<GateEvent>,
    },
    AlertSent {
        alert: AlertEvent,
    },
    /// The space's progress after the change, as `shoal progress --json`
    /// shows it.
    ProgressChanged {
        progress: Box<crate::progress::Progress>,
    },
    BlockerAdded {
        blocker: Box<BlockerEvent>,
    },
    BlockerRemoved {
        blocker: Box<BlockerEvent>,
    },
    BlockerCleared {
        blocker: Box<BlockerEvent>,
    },
    ChildCreated {
        child: crate::model::SpaceRef,
    },
    ChildRemoved {
        child: crate::model::SpaceRef,
    },
    Absorbed {
        absorb: Box<AbsorbEvent>,
    },
    AbsorbedSpace {
        absorb: Box<AbsorbEvent>,
    },
    /// With the fields of the kind the space became, or a `handoff`.
    Converted {
        handoff: Option<Box<HandoffEvent>>,
    },
    JobEnded {
        job: Box<JobEndedEvent>,
    },
    CommandRan {
        command: Box<CommandRanEvent>,
    },
    NoMergeRuns {
        merge: Box<MergeEvent>,
    },
    CiCancelled {
        cancel: Box<CiCancelEvent>,
    },
}

impl SpaceEvent {
    pub fn kind(&self) -> EventKind {
        match self {
            Self::Created { .. } => EventKind::Created,
            Self::Ready => EventKind::Ready,
            Self::SetupFailed => EventKind::SetupFailed,
            Self::Completed => EventKind::Completed,
            Self::Undone => EventKind::Undone,
            Self::RemovalStarted => EventKind::RemovalStarted,
            Self::Removed => EventKind::Removed,
            Self::Retained => EventKind::Retained,
            Self::BranchChanged => EventKind::BranchChanged,
            Self::ReviewReady { .. } => EventKind::ReviewReady,
            Self::ReviewCleared { .. } => EventKind::ReviewCleared,
            Self::BaseChanged { .. } => EventKind::BaseChanged,
            Self::ParentChanged { .. } => EventKind::ParentChanged,
            Self::Linked { .. } => EventKind::Linked,
            Self::Unlinked { .. } => EventKind::Unlinked,
            Self::AgentState { .. } => EventKind::AgentState,
            Self::ItemChanged { .. } => EventKind::ItemChanged,
            Self::ItemActivity { .. } => EventKind::ItemActivity,
            Self::DemoStarted { .. } => EventKind::DemoStarted,
            Self::DemoStopped { .. } => EventKind::DemoStopped,
            Self::SimulatorAcquired { .. } => EventKind::SimulatorAcquired,
            Self::SimulatorReleased { .. } => EventKind::SimulatorReleased,
            Self::Renamed => EventKind::Renamed,
            Self::Restored => EventKind::Restored,
            Self::AgentStarted { .. } => EventKind::AgentStarted,
            Self::AgentStopped { .. } => EventKind::AgentStopped,
            Self::AgentExited { .. } => EventKind::AgentExited,
            Self::RestoreFailed { .. } => EventKind::RestoreFailed,
            Self::ThreadOpened { .. } => EventKind::ThreadOpened,
            Self::ThreadPosted { .. } => EventKind::ThreadPosted,
            Self::ThreadForwarded { .. } => EventKind::ThreadForwarded,
            Self::ThreadResolved { .. } => EventKind::ThreadResolved,
            Self::ApprovalRequested { .. } => EventKind::ApprovalRequested,
            Self::ApprovalDecided { .. } => EventKind::ApprovalDecided,
            Self::GateDecided { .. } => EventKind::GateDecided,
            Self::AlertSent { .. } => EventKind::AlertSent,
            Self::ProgressChanged { .. } => EventKind::ProgressChanged,
            Self::BlockerAdded { .. } => EventKind::BlockerAdded,
            Self::BlockerRemoved { .. } => EventKind::BlockerRemoved,
            Self::BlockerCleared { .. } => EventKind::BlockerCleared,
            Self::ChildCreated { .. } => EventKind::ChildCreated,
            Self::ChildRemoved { .. } => EventKind::ChildRemoved,
            Self::Absorbed { .. } => EventKind::Absorbed,
            Self::AbsorbedSpace { .. } => EventKind::AbsorbedSpace,
            Self::Converted { .. } => EventKind::Converted,
            Self::JobEnded { .. } => EventKind::JobEnded,
            Self::CommandRan { .. } => EventKind::CommandRan,
            Self::NoMergeRuns { .. } => EventKind::NoMergeRuns,
            Self::CiCancelled { .. } => EventKind::CiCancelled,
        }
    }

    /// Whether the event is one of the frequent ones a space's journal
    /// keeps only the newest of, and that its log shows only with every
    /// event: turn states, progress, and forge activity other than an
    /// item closing, merging or reopening.
    pub fn is_bulk(&self) -> bool {
        use crate::forge::updates::UpdateKind;
        match self {
            Self::AgentState { .. } | Self::ProgressChanged { .. } => true,
            Self::ItemActivity { item_activity } => !matches!(
                item_activity.update.kind,
                UpdateKind::Closed | UpdateKind::Merged | UpdateKind::Reopened
            ),
            _ => false,
        }
    }

    /// The agent a start, stop or exit names.
    pub fn agent(&self) -> Option<&AgentEvent> {
        match self {
            Self::AgentStarted { agent }
            | Self::AgentStopped { agent }
            | Self::AgentExited { agent } => Some(agent),
            _ => None,
        }
    }

    /// The space a child's creation or removal names.
    pub fn child(&self) -> Option<&crate::model::SpaceRef> {
        match self {
            Self::ChildCreated { child } | Self::ChildRemoved { child } => Some(child),
            _ => None,
        }
    }
}

/// The worktree of the space that recorded an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventWorktree {
    pub path: PathBuf,
    /// Observed branch for branch changes; null for a detached HEAD.
    pub branch: Option<BranchName>,
}

/// An event's worktree in its JSON: `space_kind`, with the worktree's
/// fields for a workspace.
mod event_worktree {
    use super::EventWorktree;
    use schemars::JsonSchema;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    /// The schema of an event's worktree beside its other fields.
    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "space_kind", rename_all = "snake_case")]
    pub(super) enum Tagged<T> {
        Workspace(T),
        Chat,
    }

    pub fn serialize<S: Serializer>(
        worktree: &Option<EventWorktree>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match worktree {
            Some(worktree) => Tagged::Workspace(worktree).serialize(s),
            None => Tagged::<&EventWorktree>::Chat.serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<EventWorktree>, D::Error> {
        Ok(match Tagged::<EventWorktree>::deserialize(d)? {
            Tagged::Workspace(worktree) => Some(worktree),
            Tagged::Chat => None,
        })
    }
}

/// A handoff of a space's work from one agent tool to another: the session
/// it stopped and the one the new tool started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandoffEvent {
    pub from: crate::transcripts::HandedOverSession,
    pub to: crate::transcripts::HandedOverSession,
}

/// One side of an absorb: the space on the other side, how the absorbed
/// space's branch merged, and what the space that took it took over.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AbsorbEvent {
    /// The space that took the work, or the one it took.
    pub space: crate::model::SpaceRef,
    /// How its branch merged; none when no code merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<crate::forge::items::action::MergeMethod>,
    /// The URLs of the links that moved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<crate::item_numbers::ItemNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<crate::model::SpaceRef>,
    /// The files carried over as uncommitted changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BlockerEvent {
    #[serde(flatten)]
    pub blocker: crate::progress::RecordedBlocker,
    /// The name of the step it blocks; none for the space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// What cleared it, for a cleared one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReviewEvent {
    /// The linked issue or PR; both are null for a workspace mark.
    pub kind: Option<crate::forge::items::link::ItemKind>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DemoEvent {
    pub name: String,
    pub preset: Option<crate::demos::Preset>,
    /// The leased simulator a simulator demo runs on.
    pub udid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimulatorEvent {
    /// The lease's name, such as `default`.
    pub name: String,
    pub udid: Option<String>,
    pub device: String,
    pub runtime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentEvent {
    /// The agent's name, such as `claude`.
    pub name: crate::agent::Agent,
    /// The execution that runs it; null for a chat's agent.
    pub execution_id: Option<ExecutionId>,
    /// The mode it runs in, which tells a heavy agent from a light one;
    /// null for an agent whose execution was gone when Shoal began keeping
    /// it.
    pub mode: Option<crate::config::modes::ModeName>,
    /// The code an agent exited with; null when its wrapper disconnected
    /// without reporting one, and for a start or stop.
    pub exit_code: Option<i32>,
    /// How many processes of the agent's scope the kernel's OOM killer
    /// killed while it ran, on an exit or stop.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub oom_kills: u64,
    /// What made the launch a start carries out; absent for a stop, an
    /// exit, and a start that restores an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::launches::LaunchSource>,
    /// What stopped it, on a stop; absent where the stop's cause is not
    /// known, as for one a wrapper of an earlier release reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::agent_ends::StopCause>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ThreadEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    pub name: String,
    /// The post's text, or a forward's note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Who posted, as text names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    /// Whom it was forwarded to, as text names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// How it was resolved; none when it was reopened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::threads::OutcomeKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApprovalEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    /// What the request is for, such as `port/web` or `pr_open`.
    pub target: String,
    /// What approving it allows, as `shoal approvals` describes it.
    pub subject: String,
    pub status: crate::approvals::DecisionStatus,
}

/// What the gate made of an approval request.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GateEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    /// What approving it allows, as `shoal approvals` describes it.
    pub subject: String,
    pub verdict: crate::approvals::GateVerdict,
    pub reason: String,
    /// The `escalate` case an escalation quoted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The agent that decided, and the session it decided in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AlertEvent {
    pub message: String,
    /// The numbers of the alerts recorded on this machine, one for each
    /// recipient, by which their sender withdraws them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<i64>,
}

/// A merge into the default branch: a PR's, or one `shoal merge` pushed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergeEvent {
    /// The merged PR's URL; none for a merge `shoal merge` pushed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// The commit the merge left on the default branch.
    pub commit: shoal_refs::CommitId,
}

/// The CI runs Shoal cancelled at a conflicting PR head.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CiCancelEvent {
    /// The PR's URL.
    pub pr: String,
    /// The PR's head, which the runs ran on.
    pub commit: shoal_refs::CommitId,
    /// The web URLs of the runs it cancelled.
    pub runs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobEndedEvent {
    /// The job's name.
    pub name: String,
    /// The web URL of the run it belongs to.
    pub run: String,
    /// Why Shoal ended it, or stopped what it left.
    pub reason: String,
    /// The processes of the job's workspace Shoal stopped, as many as fit.
    pub stopped: Vec<StoppedProcess>,
    /// How many more it stopped.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted: usize,
}

/// A `shoal run` command's run, as its estimate keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommandRanEvent {
    /// The command, by its configured name or its arguments.
    pub command: crate::runs::CommandKey,
    /// The most memory it held, in bytes.
    pub peak: u64,
    pub duration_ms: u64,
    /// Whether it ran to its own end, rather than being stopped or
    /// interrupted.
    pub whole: bool,
    /// Whether the kernel's OOM killer killed a process of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oom_killed: bool,
    /// What it was admitted at, none before its repository had run a
    /// command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<crate::runs::CommandEstimate>,
}

fn is_zero<T: Default + PartialEq>(count: &T) -> bool {
    *count == T::default()
}

/// The longest command a leftover or a stopped process keeps, so a
/// delivery or an event stays small.
pub const COMMAND_LIMIT: usize = 300;

/// A process Shoal stopped, as a person recognizes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoppedProcess {
    pub pid: u32,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentStateEvent {
    /// Null once the execution that reported the state has ended.
    pub state: Option<crate::state::AgentState>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkEvent {
    pub kind: crate::forge::items::link::LinkKind,
    pub url: String,
    pub relation: crate::model::Relation,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ItemEvent {
    pub kind: crate::forge::items::link::LinkKind,
    pub url: String,
    pub action: crate::forge::items::change::ItemChange,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ItemActivityEvent {
    pub kind: crate::forge::items::link::LinkKind,
    pub url: String,
    pub update: ItemActivityUpdate,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ItemActivityUpdate {
    pub kind: crate::forge::updates::UpdateKind,
    pub message: String,
}

/// A space's event as the journal holds it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JournaledSpaceEvent {
    pub id: EventCursor,
    pub created_at: UnixTime,
    #[serde(flatten)]
    pub details: EventDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileEvent {
    pub id: EventCursor,
    pub created_at: UnixTime,
    #[serde(flatten)]
    pub details: FileEventDetails,
}

/// A file event as stored: its space may be gone, so its file carries the
/// space's identity in place of its record.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileEventDetails {
    pub kind: FileEventKind,
    /// The space the file is attached to, which may be gone.
    pub space_id: SpaceId,
    /// Null for the file of a chat without a repository.
    pub repository_id: Option<RepositoryId>,
    /// The record as `shoal files` lists it.
    pub file: crate::files::AttachedFile,
}

/// An event of Shoal itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ShoalEvent {
    pub id: EventCursor,
    pub created_at: UnixTime,
    #[serde(flatten)]
    pub details: ShoalEventDetails,
}

/// An event of Shoal itself as stored, with no space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShoalEventDetails {
    pub kind: ShoalEventKind,
    /// The daemon's release, as it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The spaces automatic cleanup removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<SpaceName>,
}

impl ShoalEventDetails {
    pub fn new(kind: ShoalEventKind) -> Self {
        Self {
            kind,
            version: None,
            error: None,
            removed: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventItem {
    Event(Box<JournaledSpaceEvent>),
    File(Box<FileEvent>),
    Shoal(Box<ShoalEvent>),
    /// The journal no longer holds every event after the requested cursor.
    Gap {
        #[serde(rename = "since")]
        after: EventCursor,
        oldest_id: EventCursor,
        latest_id: EventCursor,
    },
}

impl EventItem {
    /// The journal ID of an event; a gap has none.
    pub fn event_id(&self) -> Option<EventCursor> {
        match self {
            Self::Event(event) => Some(event.id),
            Self::File(event) => Some(event.id),
            Self::Shoal(event) => Some(event.id),
            Self::Gap { .. } => None,
        }
    }

    /// Where a replay resumes after this item: the event, or for a gap the
    /// start of the retained journal.
    pub fn cursor(&self) -> EventCursor {
        match self {
            Self::Event(event) => event.id,
            Self::File(event) => event.id,
            Self::Shoal(event) => event.id,
            Self::Gap { oldest_id, .. } => oldest_id.before(),
        }
    }
}
