use crate::model::EventCause;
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

use crate::{byte_counts::ByteCount, time::UnixTime};

pub mod text;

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

states!(EventKind: Variants {
    Created => "created",
    Ready => "ready",
    SetupFailed => "setup_failed",
    Completed => "completed",
    Undone => "undone",
    RemovalStarted => "removal_started",
    Removed => "removed",
    Retained => "retained",
    BranchChanged => "branch_changed",
    ReviewReady => "review_ready",
    ReviewCleared => "review_cleared",
    BaseChanged => "base_changed",
    ParentChanged => "parent_changed",
    Linked => "linked",
    Unlinked => "unlinked",
    AgentState => "agent_state",
    ItemChanged => "item_changed",
    ItemActivity => "item_activity",
    DemoStarted => "demo_started",
    DemoStopped => "demo_stopped",
    SimulatorAcquired => "simulator_acquired",
    SimulatorReleased => "simulator_released",
    Renamed => "renamed",
    Restored => "restored",
    Moved => "moved",
    AgentStarted => "agent_started",
    AgentStopped => "agent_stopped",
    AgentExited => "agent_exited",
    WakeFailed => "wake_failed",
    RestoreFailed => "restore_failed",
    ThreadOpened => "thread_opened",
    ThreadPosted => "thread_posted",
    ThreadForwarded => "thread_forwarded",
    ThreadResolved => "thread_resolved",
    ApprovalRequested => "approval_requested",
    ApprovalDecided => "approval_decided",
    GateDecided => "gate_decided",
    AlertSent => "alert_sent",
    OutputsReset => "outputs_reset",
    ProgressChanged => "progress_changed",
    BlockerAdded => "blocker_added",
    BlockerRemoved => "blocker_removed",
    BlockerCleared => "blocker_cleared",
    ChildCreated => "child_created",
    ChildRemoved => "child_removed",
    Absorbed => "absorbed",
    AbsorbedSpace => "absorbed_space",
    Converted => "converted",
    JobEnded => "job_ended",
    CommandRan => "command_ran",
    NoMergeRuns => "no_merge_runs",
    CiCancelled => "ci_cancelled",
});

states!(
    FileEventKind {
        Added => "file_added",
        Removed => "file_removed",
    }
);

states!(
    ShoalEventKind: Variants {
        DaemonStarted => "daemon_started",
        DaemonStopped => "daemon_stopped",
        DaemonRestarted => "daemon_restarted",
        ConfigReloaded => "config_reloaded",
        CleanupRan => "cleanup_ran",
        MachineNews => "machine_news",
    }
);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EventDetails {
    pub space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<EventWorktree>,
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

    pub fn branch(&self) -> Option<&BranchName> {
        self.worktree.as_ref()?.branch.as_ref()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpaceEvent {
    Created {
        base_ref: Option<String>,
        base_workspace: Option<crate::model::WorkspaceRef>,
        parent: Option<crate::model::SpaceRef>,
    },
    Ready,
    SetupFailed,
    Completed,
    Undone,
    RemovalStarted,
    Removed {
        parent: Option<crate::model::SpaceRef>,
    },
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_ref: Option<String>,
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
    /// It arrived here from the machine `from`.
    Moved {
        from: String,
    },
    AgentStarted {
        agent: Box<AgentEvent>,
    },
    AgentStopped {
        agent: Box<AgentEvent>,
    },
    AgentExited {
        agent: Box<AgentEvent>,
    },
    WakeFailed,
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
    OutputsReset {
        bytes: u64,
    },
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
    Converted {
        handoff: Option<Box<HandoffEvent>>,
        /// The mode the space changed to, when it kept its place and agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<crate::config::modes::ModeName>,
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
            Self::Removed { .. } => EventKind::Removed,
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
            Self::Moved { .. } => EventKind::Moved,
            Self::AgentStarted { .. } => EventKind::AgentStarted,
            Self::AgentStopped { .. } => EventKind::AgentStopped,
            Self::AgentExited { .. } => EventKind::AgentExited,
            Self::WakeFailed => EventKind::WakeFailed,
            Self::RestoreFailed { .. } => EventKind::RestoreFailed,
            Self::ThreadOpened { .. } => EventKind::ThreadOpened,
            Self::ThreadPosted { .. } => EventKind::ThreadPosted,
            Self::ThreadForwarded { .. } => EventKind::ThreadForwarded,
            Self::ThreadResolved { .. } => EventKind::ThreadResolved,
            Self::ApprovalRequested { .. } => EventKind::ApprovalRequested,
            Self::ApprovalDecided { .. } => EventKind::ApprovalDecided,
            Self::GateDecided { .. } => EventKind::GateDecided,
            Self::AlertSent { .. } => EventKind::AlertSent,
            Self::OutputsReset { .. } => EventKind::OutputsReset,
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

    /// A space's journal keeps only the newest of the bulk events, and its
    /// log shows them only with every event.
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

    pub fn agent(&self) -> Option<&AgentEvent> {
        match self {
            Self::AgentStarted { agent }
            | Self::AgentStopped { agent }
            | Self::AgentExited { agent } => Some(agent),
            _ => None,
        }
    }

    pub fn child(&self) -> Option<&crate::model::SpaceRef> {
        match self {
            Self::ChildCreated { child } | Self::ChildRemoved { child } => Some(child),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventWorktree {
    pub path: PathBuf,
    pub branch: Option<BranchName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandoffEvent {
    pub from: crate::transcripts::HandedOverSession,
    pub to: crate::transcripts::HandedOverSession,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AbsorbEvent {
    pub space: crate::model::SpaceRef,
    /// Only in stored events of absorbs that still merged code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<crate::forge::items::action::MergeMethod>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktrees: Vec<crate::model::WorktreeRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<crate::item_numbers::ItemNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<crate::model::SpaceRef>,
    /// Only in stored events, as `method`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BlockerEvent {
    #[serde(flatten)]
    pub blocker: crate::progress::RecordedBlocker,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReviewEvent {
    pub kind: Option<crate::forge::items::link::ItemKind>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DemoEvent {
    pub name: String,
    pub preset: Option<crate::demos::Preset>,
    pub udid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SimulatorEvent {
    pub name: String,
    pub udid: Option<String>,
    pub device: String,
    pub runtime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentEvent {
    pub name: crate::agent::Agent,
    pub execution_id: Option<ExecutionId>,
    /// The mode it runs in, which tells a heavy agent from a light one;
    /// null for an agent whose execution was gone when Shoal began keeping
    /// it.
    pub mode: Option<crate::config::modes::ModeName>,
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub oom_kills: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::launches::LaunchSource>,
    /// What stopped it, on a stop; absent where the stop's cause is not
    /// known, as for one a wrapper of an earlier release reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::agent_ends::EndCause>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ThreadEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::threads::OutcomeKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApprovalEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    pub target: String,
    pub subject: String,
    pub status: crate::approvals::DecisionStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GateEvent {
    #[serde(flatten)]
    pub number: crate::item_numbers::ItemNumber,
    pub subject: String,
    pub verdict: crate::approvals::GateVerdict,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AlertEvent {
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergeEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    pub commit: shoal_refs::CommitId,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CiCancelEvent {
    pub pr: String,
    pub commit: shoal_refs::CommitId,
    pub runs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobEndedEvent {
    pub name: String,
    pub run: String,
    pub reason: String,
    pub stopped: Vec<StoppedProcess>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommandRanEvent {
    pub command: crate::runs::CommandKey,
    pub peak: ByteCount,
    pub duration_ms: u64,
    pub end: crate::runs::RunEnd,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oom_killed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<crate::runs::Estimate>,
    /// What Shoal stopped it for, none where Shoal did not stop it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<crate::runs::CommandStop>,
    /// The least admission counted it at while its prediction held, none
    /// where nothing predicted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted: Option<crate::runs::Predicted>,
}

fn is_zero<T: Default + PartialEq>(count: &T) -> bool {
    *count == T::default()
}

/// The longest command a leftover or a stopped process keeps, so a
/// delivery or an event stays small.
pub const COMMAND_LIMIT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoppedProcess {
    pub pid: u32,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentStateEvent {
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
    pub space_id: SpaceId,
    pub repository_id: Option<RepositoryId>,
    pub file: crate::files::AttachedFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ShoalEvent {
    pub id: EventCursor,
    pub created_at: UnixTime,
    #[serde(flatten)]
    pub details: ShoalEventDetails,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShoalEventDetails {
    pub kind: ShoalEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<SpaceName>,
    /// What news of the machine says, for `machine_news` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub news: Option<MachineNews>,
}

/// News of a machine, as its owner and the agents running on it hear it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineNews {
    pub kind: crate::alerts::AlertKind,
    pub message: String,
}

impl ShoalEventDetails {
    pub fn news(kind: crate::alerts::AlertKind, message: &str) -> Self {
        Self {
            news: Some(MachineNews {
                kind,
                message: message.to_owned(),
            }),
            ..Self::new(ShoalEventKind::MachineNews)
        }
    }

    pub fn new(kind: ShoalEventKind) -> Self {
        Self {
            kind,
            version: None,
            error: None,
            removed: Vec::new(),
            news: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventItem {
    Event(Box<JournaledSpaceEvent>),
    File(Box<FileEvent>),
    Shoal(Box<ShoalEvent>),
    Gap {
        #[serde(rename = "since")]
        after: EventCursor,
        oldest_id: EventCursor,
        latest_id: EventCursor,
    },
}

impl EventItem {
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
