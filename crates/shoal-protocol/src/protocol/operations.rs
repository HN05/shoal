use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{CreationOptions, ErrorCode, Forwarding, Lifetime, PullHead, Target};
use crate::space_names::SpaceSelector;
use crate::{
    agent::ModelChoice,
    approvals::{ApprovalRequest, DecisionStatus},
    forge::items::create::PullOptions,
    links::OpenOutcome,
    model::{MergedBranch, QueueEntry, Unmerged, Workspace},
};

/// Requests about operations: work the daemon runs in a worker process of
/// its own, so that it continues when its caller goes.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OperationMethod {
    /// Start `spec` under the caller's scope; answers with
    /// [`super::Body::OperationStarted`]. The worker runs with `env`, the
    /// caller's environment, else with the daemon's.
    StartOperation {
        spec: OperationSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<BTreeMap<String, String>>,
    },
    /// Long-lived: the progress of `operation` after its first `after`
    /// events, each as [`super::Body::OperationEvent`], then its end as
    /// [`super::Body::OperationEnded`].
    FollowOperation {
        operation: OperationRef,
        after: u64,
    },
    /// Interrupt the worker of `operation`, as an interrupt of the command
    /// that ran its work would.
    CancelOperation {
        operation: OperationRef,
    },
    /// Open a workspace in `repository` where `start` says and start
    /// preparing it, with `env` as [`Self::StartOperation`] takes it.
    /// Refuses an agent that cannot run there, or an issue that is not open,
    /// before anything is created. Answers with
    /// [`super::Body::WorkspaceStarted`].
    StartWorkspace {
        repository: crate::repository::Selector,
        #[serde(flatten)]
        start: WorkspaceStart,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        /// Where the worktree of a workspace on a branch goes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<std::path::PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_profile: Option<String>,
        /// The space opening the workspace, which it goes below; `None`
        /// gives it to the user.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<SpaceSelector>,
        /// Apply only when the workspace is new.
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
        /// An issue number or URL of the repository.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<crate::forge::items::reference::ItemInput>,
        /// Whether it takes on `issue` while other spaces work it.
        #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
        claim: crate::links::issue::Claim,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<crate::forge::items::reference::ItemInput>,
        /// The agent its preparation queues, working on `issue` unless it
        /// names a task of its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<Box<LaunchRequest>>,
        /// The agent the caller starts itself once setup succeeds. It waits
        /// in the queue for a retried setup should setup fail.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waiting: Option<Box<QueuedLaunch>>,
        /// What `agent` waits for besides the preparation. A new
        /// workspace's preparation waits for it too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blockers: Vec<crate::progress::Blocker>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<BTreeMap<String, String>>,
        /// The starting queue entry whose launch opens the workspace. One a
        /// scoped process queued opens it in that process's scope.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queue_entry: Option<shoal_ids::queue_entry_ids::QueueEntryId>,
    },
    /// Create the workspace `launch` describes without starting an agent,
    /// as `shoal create` does, and prepare it with `env`. A new workspace
    /// goes below the space the launch names, else below `below`. A launch
    /// that names anything only an agent takes, such as a mode, is refused.
    /// Answers with [`super::Body::WorkspaceStarted`].
    StartCreation {
        launch: Box<crate::launches::Launch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        below: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<BTreeMap<String, String>>,
    },
    /// Create a child of the space `parent` and start preparing it, with
    /// the checks of [`Self::StartWorkspace`]. It works on the new branch
    /// `name`, or with `copy` on a copy of that workspace, on `name` or else
    /// a branch named after the copied one.
    StartChild {
        parent: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copy: Option<super::CopySource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<crate::forge::items::reference::ItemInput>,
        /// Whether it takes on `issue` while other spaces work it.
        #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
        claim: crate::links::issue::Claim,
        /// The agent its preparation queues, as for [`Self::StartWorkspace`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<Box<LaunchRequest>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<BTreeMap<String, String>>,
    },
    ReportProgress {
        id: String,
        report: Report,
    },
    /// Long-lived: start `order`, a move, under the caller's scope on the
    /// machine of its spaces, answering with
    /// [`super::Body::OperationStarted`], then follow it from its first
    /// event as [`Self::FollowOperation`] does. The worker runs with `env`
    /// as [`Self::StartOperation`] takes it.
    StartMove {
        order: Box<crate::transfer::MoveOrder>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<BTreeMap<String, String>>,
    },
}

impl OperationMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::FollowOperation { .. } | Self::StartMove { .. } => Lifetime::Open,
            Self::StartOperation { .. }
            | Self::CancelOperation { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. } => Lifetime::Reply,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Started {
    pub id: String,
}

/// An operation a request names: its ID, and the space it works in where
/// the caller knows it. The space takes the request to the machine that
/// runs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceSelector>,
}

impl OperationRef {
    pub fn here(id: String) -> Self {
        Self { id, space: None }
    }

    /// Operation `id`, which works in `space`, wherever that space runs.
    pub fn in_space(id: String, space: SpaceSelector) -> Self {
        Self {
            id,
            space: Some(space),
        }
    }
}

/// Where a workspace [`OperationMethod::StartWorkspace`] opens starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceStart {
    /// A new branch of this name, from the request's `base`.
    Name(String),
    /// A new branch of exactly this name, as the user typed it, from the
    /// request's `base`; refused rather than suffixed when the name is taken.
    Typed(String),
    /// An existing branch, local or remote, reopening the workspace on it.
    Branch(String),
    /// A new workspace at the request's `base`, else at the default
    /// branch's head, without a branch or setup; it takes no path or Git
    /// profile.
    Commit,
    /// PR `url`'s head, at a commit, reopening the workspace made for the
    /// PR; it takes no base, path or Git profile.
    PullHead {
        url: crate::forge::items::reference::ItemRef,
        head: PullHead,
    },
    /// A copy of another workspace of the repository on a new branch,
    /// `branch` or else one named after the copied one's; it takes no base.
    Copy {
        source: super::CopySource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// `branch` is the user's own name, which the copy's branch takes
        /// exactly or is refused, as [`Self::Typed`] does.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        typed: bool,
    },
    /// The recorded workspace of the repository this selector names,
    /// reopened for a launch in it, never created again; it takes no base,
    /// path, Git profile or parent.
    Workspace(SpaceSelector),
}

/// The preparation of a workspace a request opened, with the workspace as
/// it began and the queue entry of the agent the request queued there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartedWorkspace {
    /// None while the preparation waits, as the workspace's
    /// `preparation_waits` says, for the daemon to start it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
    pub workspace: Box<Workspace>,
    #[serde(default)]
    pub reused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<Box<crate::model::QueueEntry>>,
    /// What assigning its issue on the forge warns of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// What the daemon hands an operation's worker on its standard input.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Order {
    pub id: String,
    pub spec: OperationSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperationSpec {
    Prepare {
        workspace: SpaceSelector,
        #[serde(flatten)]
        steps: Preparation,
    },
    /// Push the workspace's branch, then open its PR or link the open one.
    OpenPull {
        workspace: SpaceSelector,
        options: PullOptions,
    },
    /// Merge the workspace's branch as `options` say.
    Merge {
        workspace: SpaceSelector,
        options: crate::model::MergeOptions,
    },
    /// Undo the latest local merge of the workspace's branch.
    Unmerge { workspace: SpaceSelector },
    /// Run the push the user approved in request `approval`, then let the
    /// daemon decide the request, opening the PR it proposed.
    Push {
        workspace: SpaceSelector,
        approval: String,
        push: crate::approvals::PushSpecification,
    },
    /// Move spaces to another machine or a file, as
    /// [`OperationMethod::StartMove`] starts it.
    Move {
        order: Box<crate::transfer::MoveOrder>,
    },
    /// Finish the move `record` records, whose worker went before it ended,
    /// as when the machine restarted during it.
    FinishMove {
        record: Box<crate::transfer::MoveRecord>,
    },
}

/// The steps of a workspace's preparation. It creates a missing worktree,
/// then runs setup, links `pr`, runs the post-setup hook and queues `agent`.
/// Linking `pr` only warns when refused. A failed worktree or setup leaves
/// `agent`, or else `waiting`, in the queue for a retried preparation.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Preparation {
    pub setup: bool,
    pub post_setup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<crate::forge::items::reference::ItemInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Box<QueuedLaunch>>,
    /// The agent the caller starts itself once setup succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Box<QueuedLaunch>>,
}

/// An agent to queue in a ready workspace. A request names it as a
/// [`LaunchRequest`], which the daemon resolves into the launch it queues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedLaunch<A = crate::agent::Agent> {
    pub agent: A,
    /// Its first message when no issue gives it one.
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// The permissions `--permission` gives its agent, whatever its mode's.
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The model and effort requested over the configured ones.
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    pub model: ModelChoice,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// The session the agent starts from a fork of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<shoal_ids::agent_session_ids::AgentSessionId>,
    /// The issue the agent works on, which prompts it instead of `prompt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<LaunchIssue>,
    /// The CI run the agent starts on where no issue prompts it, which
    /// prompts it instead of `prompt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<crate::forge::items::reference::ItemRef>,
    /// The variables that place its start beside the caller's terminal;
    /// without them it starts as one from no terminal does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    /// Start at once regardless of the limits, which a scoped caller does as
    /// its `skip_queue` permission allows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The caller runs the agent in its own terminal or process. The queue
    /// leaves the agent's entry to it while the caller holds it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    /// Discard the stopped or asleep agent of the workspace it starts in as
    /// it queues, so it takes that agent's place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    /// What made the launch, which its agent's start records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::launches::LaunchSource>,
}

impl<A> QueuedLaunch<A> {
    pub fn new(agent: A) -> Self {
        Self {
            agent,
            prompt: None,
            mode: None,
            narrowing: Default::default(),
            model: ModelChoice::default(),
            args: Vec::new(),
            fork: None,
            issue: None,
            run: None,
            env: None,
            now: false,
            here: false,
            replace: false,
            source: None,
        }
    }
}

impl<A> QueuedLaunch<A> {
    /// Work on `issue` unless the launch names an issue, a run or a task
    /// of its own.
    pub fn default_issue(&mut self, issue: LaunchIssue) {
        let own = self.issue.is_some() || self.run.is_some() || self.prompt.is_some();
        if !own && self.args.is_empty() {
            self.issue = Some(issue);
        }
    }

    fn map_agent<B>(self, agent: impl FnOnce(A) -> B) -> QueuedLaunch<B> {
        let Self {
            agent: own,
            prompt,
            mode,
            narrowing,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            source,
        } = self;
        QueuedLaunch {
            agent: agent(own),
            prompt,
            mode,
            narrowing,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            source,
        }
    }
}

/// A launch a client asks for: the agent it names, else the space's
/// `agent.default`.
pub type LaunchRequest = QueuedLaunch<Option<crate::agent::Agent>>;

impl LaunchRequest {
    pub fn run_by(self, agent: crate::agent::Agent) -> QueuedLaunch {
        self.map_agent(|_| agent)
    }
}

impl From<QueuedLaunch> for LaunchRequest {
    fn from(launch: QueuedLaunch) -> Self {
        launch.map_agent(Some)
    }
}

/// The issue a queued agent works on. The start looks up its URL for the
/// prompt; the queue shows its title and ranks by its labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LaunchIssue {
    pub url: crate::forge::items::reference::ItemRef,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

impl OperationSpec {
    /// The workspace the operation works in; none for a move, which works
    /// in its spaces.
    pub fn workspace_mut(&mut self) -> Option<&mut SpaceSelector> {
        match self {
            Self::Prepare { workspace, .. }
            | Self::OpenPull { workspace, .. }
            | Self::Merge { workspace, .. }
            | Self::Unmerge { workspace }
            | Self::Push { workspace, .. } => Some(workspace),
            Self::Move { .. } | Self::FinishMove { .. } => None,
        }
    }

    /// The workspace whose machine runs the operation: a preparation runs
    /// setup in that machine's worktree, and a merge or unmerge changes that
    /// machine's checkout. `None` runs it on the caller's machine, in the
    /// caller's environment, as a push needs.
    pub fn machine_space(&self) -> Option<&SpaceSelector> {
        match self {
            Self::Prepare { workspace, .. }
            | Self::Merge { workspace, .. }
            | Self::Unmerge { workspace } => Some(workspace),
            Self::OpenPull { .. }
            | Self::Push { .. }
            | Self::Move { .. }
            | Self::FinishMove { .. } => None,
        }
    }

    pub fn kind(&self) -> OperationKind {
        match self {
            Self::Prepare { .. } => OperationKind::Prepare,
            Self::OpenPull { .. } => OperationKind::OpenPull,
            Self::Merge { .. } => OperationKind::Merge,
            Self::Unmerge { .. } => OperationKind::Unmerge,
            Self::Push { .. } => OperationKind::Push,
            Self::Move { .. } => OperationKind::Move,
            Self::FinishMove { .. } => OperationKind::FinishMove,
        }
    }
}

shoal_states::states!(
    OperationKind {
        Prepare => "prepare",
        OpenPull => "open_pull",
        Merge => "merge",
        Unmerge => "unmerge",
        Push => "push",
        Move => "move",
        FinishMove => "finish_move",
    }
);

impl OperationKind {
    /// What a workspace does while the operation runs, as people read it.
    pub fn doing(self) -> &'static str {
        match self {
            Self::Prepare => "preparing",
            Self::OpenPull => "opening a PR",
            Self::Merge => "merging",
            Self::Unmerge => "undoing a merge",
            Self::Push => "pushing",
            Self::Move | Self::FinishMove => "moving it",
        }
    }
}

shoal_states::states!(Step {
    WorktreeStarted => "worktree_started",
    SetupStarted => "setup_started",
    PostSetupStarted => "post_setup_started",
    /// What preparation runs after setup and its hook may start now.
    PostSetupEnded => "post_setup_ended",
    Ready => "ready",
    PrLinked => "pr_linked",
    AgentQueued => "agent_queued",
    PushStarted => "push_started",
    Pushed => "pushed",
    MergeStarted => "merge_started",
    UnmergeStarted => "unmerge_started",
    /// A move stops a space's agents and writes its package.
    MovePacking => "move_packing",
    /// A move hands a package to another machine.
    MoveDelivering => "move_delivering",
    /// A move ends a delivered space here.
    MoveEnding => "move_ending",
});

shoal_states::states!(Stream {
    Stdout => "stdout",
    Stderr => "stderr",
});

/// What an operation reports while it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Progress {
    Step {
        step: Step,
    },
    /// A line its processes wrote, without its line ending.
    Output {
        stream: Stream,
        line: String,
    },
}

/// The `index`th event of an operation, from 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OperationEvent {
    pub index: u64,
    #[serde(flatten)]
    pub progress: Progress,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    Step(Step),
    Ended(Ended),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Succeeded(Box<Outcome>),
    Failed(Failure),
}

/// What a successful operation did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Prepared(Box<Prepared>),
    Opened(OpenOutcome),
    Merged(MergedBranch),
    Unmerged(Unmerged),
    Decided(Box<crate::approvals::ApprovalRequest>),
    Moved(crate::transfer::MoveReport),
}

/// A prepared workspace, ready, and the agent queued in it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Prepared {
    pub workspace: Box<Workspace>,
    pub agent: Option<QueueEntry>,
}

impl TryFrom<Outcome> for Prepared {
    type Error = anyhow::Error;

    fn try_from(outcome: Outcome) -> anyhow::Result<Self> {
        let Outcome::Prepared(prepared) = outcome else {
            anyhow::bail!("the operation ended with an unexpected outcome");
        };
        Ok(*prepared)
    }
}

// What each kind of operation returns, read from its outcome.
macro_rules! outcomes {
    ($($variant:ident($payload:ty)),+ $(,)?) => {$(
        impl TryFrom<Outcome> for $payload {
            type Error = anyhow::Error;

            fn try_from(outcome: Outcome) -> anyhow::Result<Self> {
                match outcome {
                    Outcome::$variant(value) => Ok(value),
                    _ => anyhow::bail!("the operation ended with an unexpected outcome"),
                }
            }
        }
    )+};
}

outcomes!(
    Opened(OpenOutcome),
    Merged(MergedBranch),
    Unmerged(Unmerged),
    Decided(Box<crate::approvals::ApprovalRequest>),
    Moved(crate::transfer::MoveReport)
);

/// Why an operation failed, typed as far as its caller acts on it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Failure {
    /// Creating the worktree failed; the workspace is kept as failed, with
    /// its worktree still to create.
    WorktreeFailed {
        message: String,
    },
    /// The setup command failed; the workspace is kept as failed.
    SetupFailed {
        message: String,
    },
    /// Setup never ran, as when the daemon refused or did not register it;
    /// the workspace is kept as failed.
    SetupNotStarted {
        message: String,
    },
    /// The setup command exited with `exit_code`, but Shoal could not verify
    /// that its processes ended; the workspace is kept.
    SetupUnverified {
        exit_code: i32,
    },
    /// The post-setup hook failed; the ready workspace is kept.
    HookFailed {
        message: String,
    },
    PushFailed {
        message: String,
    },
    /// Merging or unmerging waits for the user's decision on `request`, or
    /// was denied.
    Approval {
        request: Box<ApprovalRequest>,
    },
    /// The operation ends what the caller has to consent to first, as
    /// `question` asks; it changed nothing.
    Unconfirmed {
        question: String,
    },
    /// The daemon refused a request of the operation.
    Refused {
        code: ErrorCode,
        message: String,
    },
    Failed {
        message: String,
    },
}

impl Failure {
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::WorktreeFailed { message }
            | Self::SetupFailed { message }
            | Self::SetupNotStarted { message }
            | Self::HookFailed { message }
            | Self::PushFailed { message }
            | Self::Refused { message, .. }
            | Self::Failed { message }
            | Self::Unconfirmed { question: message } => Some(message),
            Self::SetupUnverified { .. } | Self::Approval { .. } => None,
        }
    }

    /// The code a caller acts on.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::WorktreeFailed { .. }
            | Self::SetupFailed { .. }
            | Self::SetupNotStarted { .. }
            | Self::SetupUnverified { .. } => ErrorCode::SetupFailed,
            Self::HookFailed { .. } => ErrorCode::HookFailed,
            Self::PushFailed { .. } => ErrorCode::PushFailed,
            Self::Approval { request } if request.status == DecisionStatus::Denied => {
                ErrorCode::ApprovalDenied
            }
            Self::Refused { code, .. } => code.clone(),
            Self::Unconfirmed { .. } => ErrorCode::Unconfirmed,
            Self::Approval { .. } | Self::Failed { .. } => ErrorCode::OperationFailed,
        }
    }
}

impl OperationMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::StartOperation { .. }
            | Self::FollowOperation { .. }
            | Self::CancelOperation { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. }
            | Self::StartMove { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::FollowOperation { .. } => true,
            Self::StartOperation { .. }
            | Self::CancelOperation { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. }
            | Self::StartMove { .. } => false,
        }
    }
}

impl OperationMethod {
    /// A move, an operation named with its space, and one that runs on its
    /// space's machine go to that machine. The rest run where the caller
    /// runs.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::CancelOperation { .. } => Forwarding::Online,
            Self::StartMove { .. } | Self::FollowOperation { .. } => Forwarding::Streamed,
            Self::StartOperation { spec, .. } if spec.machine_space().is_some() => {
                Forwarding::Online
            }
            Self::StartOperation { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. } => Forwarding::Never,
        }
    }

    /// A move takes removed spaces too, which it names in its set, so it
    /// goes to the machine that keeps the record of one no machine runs.
    pub fn kept(&self) -> Option<crate::hub::directory::Keeps> {
        match self {
            Self::StartMove { .. } => Some(crate::hub::directory::Keeps::Record),
            Self::CancelOperation { .. }
            | Self::FollowOperation { .. }
            | Self::StartOperation { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. } => None,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::FollowOperation { operation, .. } | Self::CancelOperation { operation } => {
                operation.space.as_ref().map(Target::Space)
            }
            Self::StartOperation { spec, .. } => spec.machine_space().map(Target::Space),
            // It names its spaces by ID, as a set.
            Self::StartMove { .. }
            | Self::StartWorkspace { .. }
            | Self::StartCreation { .. }
            | Self::StartChild { .. }
            | Self::ReportProgress { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests;
