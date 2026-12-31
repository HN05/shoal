use crate::model::{
    ChangedOnBothSides, CheckoutSync, CleanupReason, Completion, Execution, PortReservation,
    QueueEntry, Space, SpaceRef, Workspace,
};
use crate::resources::ResourceLease;
use crate::sim::Simulator;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Inspection {
    pub issues: Vec<crate::links::issue::Registration>,
    pub completion: Option<Completion>,
    pub pr_cleanup: Option<crate::links::pr::Registration>,
    pub workspace: Workspace,
    pub executions: Vec<Execution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<crate::sessions::Origin>,
    pub ports: Vec<PortReservation>,
    pub resources: Vec<ResourceLease>,
    pub simulators: Vec<Simulator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiffSummary {
    pub files_changed: u64,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceStatus {
    pub space: Box<Space>,
    /// What the worktree it works in holds; none for a space without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Box<WorktreeStatus>>,
    pub issues: Vec<crate::links::issue::Registration>,
    pub completion: Option<Completion>,
    pub pr_cleanup: Option<crate::links::pr::Registration>,
    #[serde(flatten)]
    pub attention: Attention,
    #[serde(default)]
    pub prs: Vec<crate::forge::activity::status::PrStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_states: Vec<IssueStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<crate::config::permissions::Permissions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions_error: Option<String>,
    pub cleanup_reason: CleanupReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_at: Option<crate::time::UnixTime>,
    #[serde(default)]
    pub cleanup_error: Option<String>,
    /// The spaces of the CI jobs running for the space's PR or branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<Space>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_jobs: Vec<QueueEntry>,
    /// The launch or restore of the space's agent while it waits in the
    /// queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_agent: Option<QueueEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_retry: Option<crate::executions::TurnRetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_retry: Option<crate::executions::ProxyRetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
    /// The latest turn whose usage the space's agents recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<crate::usage::Turn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<crate::conversion_status::ConversionStatus>,
    /// The daemon's work for the space that runs now, the oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running_units: Vec<crate::running_units::RunningUnit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportedStatus {
    pub space: crate::hub::directory::Listed,
    pub machine: crate::hub::Member,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
}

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

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Attention {
    pub unread_notifications: u64,
    #[serde(default)]
    pub waiting_threads: usize,
    #[serde(default)]
    pub pending_approvals: usize,
    #[serde(default)]
    pub attached_files: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WorktreeStatus {
    pub executions: Vec<Execution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<crate::sessions::Origin>,
    pub ports: Vec<PortReservation>,
    pub resources: Vec<ResourceLease>,
    pub simulators: Vec<Simulator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<crate::containers::ContainerProject>,
    pub setup_finished: bool,
    pub diff: Option<DiffSummary>,
    pub diff_error: Option<String>,
    #[serde(default)]
    pub leftover_count: usize,
    #[serde(default)]
    pub leftovers: Vec<crate::processes::Leftover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<CheckoutSync>,
    /// Boxed to keep the response small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_on_both_sides: Option<Box<ChangedOnBothSides>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readers: Vec<SpaceRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueStatus {
    pub url: crate::forge::items::reference::ItemRef,
    pub state: Option<crate::forge::items::item::ItemState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
