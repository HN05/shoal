//! A space's status and the workspace inspection it builds on.
use crate::model::{
    ChangedOnBothSides, CheckoutSync, CleanupReason, Completion, Execution, PortReservation,
    QueueEntry, ReviewMark, Space, SpaceLinks, SpaceRef, Workspace,
};
use crate::resources::ResourceLease;
use crate::sim::Simulator;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Inspection {
    /// The assigned issues in the order they were assigned.
    pub issues: Vec<crate::links::issue::Registration>,
    pub completion: Option<Completion>,
    pub pr_cleanup: Option<crate::links::pr::Registration>,
    pub workspace: Workspace,
    pub executions: Vec<Execution>,
    /// The places Shoal created for the workspace, such as a session whose
    /// launch failed and left its shell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<crate::sessions::Origin>,
    pub ports: Vec<PortReservation>,
    pub resources: Vec<ResourceLease>,
    pub simulators: Vec<Simulator>,
    /// The other joined machine that runs it and answered for it, where
    /// its worktree is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiffSummary {
    pub files_changed: u64,
    pub insertions: u64,
    pub deletions: u64,
}

/// A space's status: what every space has, and under `kind` the space's
/// own record with what only its kind has.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceStatus {
    #[serde(flatten)]
    pub space: SpaceDetail,
    /// The assigned issues in the order they were assigned.
    pub issues: Vec<crate::links::issue::Registration>,
    pub completion: Option<Completion>,
    pub pr_cleanup: Option<crate::links::pr::Registration>,
    #[serde(flatten)]
    pub attention: Attention,
    /// The current state of each watched PR.
    #[serde(default)]
    pub prs: Vec<crate::forge::activity::status::PrStatus>,
    /// The current state of each assigned issue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_states: Vec<IssueStatus>,
    /// What its agents may do, each with where it comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<crate::config::permissions::Permissions>,
    /// Why its permissions could not be resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions_error: Option<String>,
    /// Why automatic cleanup keeps it now.
    pub cleanup_reason: CleanupReason,
    /// When automatic cleanup removes it, while its grace period runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_at: Option<crate::time::UnixTime>,
    /// The workspaces of the CI jobs running for its PR, or a workspace's
    /// branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<Workspace>,
    /// The CI jobs waiting to start for its PR, or a workspace's branch,
    /// each with what holds it back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_jobs: Vec<QueueEntry>,
    /// The retry of the agent's turn an API failure ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_retry: Option<crate::executions::TurnRetry>,
    /// The request the agent's proxy waits to retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_retry: Option<crate::executions::ProxyRetry>,
    /// The other joined machine that runs it and answered for it, which
    /// keeps its sessions and transcripts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

/// What a space's machine last reported of it to the hub, which is its
/// status while that machine is offline; or for a space that waits in the
/// hub's pool, what the pool keeps of it, under the hub's machine.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportedStatus {
    pub space: crate::hub::directory::Listed,
    pub machine: crate::hub::Member,
    /// Whether it waits in the hub's pool for a machine to claim it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
}

/// A space's status: its machine's, or while another machine that runs it
/// is offline, what that machine last reported.
#[derive(Debug)]
pub enum StatusAnswer {
    Live(Box<SpaceStatus>),
    Reported(Box<ReportedStatus>),
}

impl TryFrom<crate::protocol::Body> for StatusAnswer {
    type Error = anyhow::Error;

    fn try_from(body: crate::protocol::Body) -> anyhow::Result<Self> {
        match body {
            crate::protocol::Body::SpaceStatus(status) => Ok(Self::Live(status)),
            crate::protocol::Body::ReportedStatus(reported) => Ok(Self::Reported(reported)),
            body => Err(body.unexpected("SpaceStatus")),
        }
    }
}

/// What awaits the user about a space.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Attention {
    /// Unread notifications about the space.
    pub unread_notifications: u64,
    /// Threads it opened that wait for their holder.
    #[serde(default)]
    pub waiting_threads: usize,
    /// Approval requests that wait for a decision: those the space made or
    /// proposed, and those it decides.
    #[serde(default)]
    pub pending_approvals: usize,
    /// Files attached to it, including those its completion handed back.
    #[serde(default)]
    pub attached_files: usize,
}

/// The space a status describes: a workspace with what its worktree adds,
/// or a chat.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpaceDetail {
    Workspace(Box<WorktreeStatus>),
    Chat { chat: Box<Space> },
}

impl SpaceDetail {
    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace(status) => &status.workspace.id,
            Self::Chat { chat } => &chat.id,
        }
    }

    pub fn number(&self) -> shoal_ids::space_ids::SpaceNumber {
        match self {
            Self::Workspace(status) => status.workspace.number,
            Self::Chat { chat } => chat.number,
        }
    }

    /// Its number with its name, as text that names it does.
    pub fn label(&self) -> String {
        match self {
            Self::Workspace(status) => status.workspace.label(),
            Self::Chat { chat } => chat.label(),
        }
    }

    /// What user-facing text calls it: `workspace` or `chat`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Workspace(_) => "workspace",
            Self::Chat { .. } => "chat",
        }
    }

    /// The workspace and what its worktree adds; a chat has none.
    pub fn worktree(&self) -> Option<&WorktreeStatus> {
        match self {
            Self::Workspace(status) => Some(status),
            Self::Chat { .. } => None,
        }
    }

    /// The issues, PRs and CI runs it links.
    pub fn links(&self) -> &SpaceLinks {
        match self {
            Self::Workspace(status) => &status.workspace.links,
            Self::Chat { chat } => &chat.links,
        }
    }

    /// Where its agent is in its work.
    pub fn progress(&self) -> Option<&crate::progress::Progress> {
        match self {
            Self::Workspace(status) => status.workspace.progress.as_ref(),
            Self::Chat { chat } => chat.progress.as_ref(),
        }
    }

    /// Its ready-for-review marks.
    pub fn review(&self) -> &[ReviewMark] {
        match self {
            Self::Workspace(status) => &status.workspace.review,
            Self::Chat { chat } => &chat.review,
        }
    }
}

/// A workspace's status that needs its worktree, with its record.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeStatus {
    pub workspace: Workspace,
    pub executions: Vec<Execution>,
    /// The places Shoal created for the workspace, such as a session whose
    /// launch failed and left its shell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<crate::sessions::Origin>,
    pub ports: Vec<PortReservation>,
    pub resources: Vec<ResourceLease>,
    pub simulators: Vec<Simulator>,
    /// Its Compose project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<crate::containers::ContainerProject>,
    pub setup_finished: bool,
    pub diff: Option<DiffSummary>,
    pub diff_error: Option<String>,
    /// Why the daemon's automatic cleanup fails in this workspace.
    #[serde(default)]
    pub cleanup_error: Option<String>,
    /// How many processes are still running after what started them exited,
    /// as the cleanup sweep last found them.
    #[serde(default)]
    pub leftover_count: usize,
    /// The first of them.
    #[serde(default)]
    pub leftovers: Vec<crate::processes::Leftover>,
    /// How the background sync of the repository's default branch went,
    /// once the daemon has tried it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<CheckoutSync>,
    /// The last check against the default conflict target, when it checked
    /// the committed HEAD; boxed to keep the response small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_on_both_sides: Option<Box<ChangedOnBothSides>>,
    /// The chats running or stopped in its worktree, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chats: Vec<SpaceRef>,
}

/// The state of the issue at `url`; a failed lookup leaves `state` empty and
/// records its error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueStatus {
    pub url: crate::forge::items::reference::ItemRef,
    pub state: Option<crate::forge::items::item::ItemState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
