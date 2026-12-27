use super::{Checkpoint, Head, SpaceLinks, SpaceRef};
use crate::space_names::SpaceName;
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeNumber;
use shoal_refs::{BranchName, CommitId};

shoal_states::states!(EventCause {
    Requested => "requested",
    Manual => "manual",
    Idle => "idle",
    Issue => "issue",
    Pr => "pr",
    Completion => "completion",
    MissingDirectory => "missing_directory",
    DiskSpace => "disk_space",
    Merged => "merged",
    /// The base workspace was removed and its own took its place, or, in
    /// earlier versions, the parent workspace.
    Removed => "removed",
    Parent => "parent",
    Repository => "repository",
    ParentCompletion => "parent_completion",
    StartFailed => "start_failed",
    /// In earlier versions, the work a new workspace's agent waited for was
    /// done, and its worktree built on that work's branch.
    Blocker => "blocker",
    Absorbed => "absorbed",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UntrackedWorktree {
    pub repository_id: RepositoryId,
    pub path: std::path::PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptBranch {
    pub repository_id: RepositoryId,
    pub repository: String,
    pub branch: BranchName,
    pub head: CommitId,
    pub kept_at: crate::time::UnixTime,
    pub unpushed_commits: u64,
    pub committed_at: crate::time::UnixTime,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchTarget {
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub head: CommitId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovedSpace {
    #[serde(default, skip_serializing_if = "crate::labels::Labels::is_empty")]
    pub labels: crate::labels::Labels,
    /// Named as removal records and exports of workspaces have always
    /// named it.
    #[serde(rename = "workspace_id")]
    pub space_id: SpaceId,
    pub repository_id: Option<RepositoryId>,
    pub name: SpaceName,
    pub parent: SpaceRef,
    pub links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<crate::executions::StoppedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_sessions: Vec<crate::executions::LastSession>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::SessionFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<KeptLaunch>,
    /// The `shoal run` commands that waited or ran, which only a package of
    /// a space that goes on elsewhere holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<crate::handed_runs::KeptRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Box<crate::progress::KeptProgress>>,
    pub cause: EventCause,
    pub removed_at: crate::time::UnixTime,
    pub expires_at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The priority set on the space, which its restore sets again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<crate::priority::Priority>,
    /// The base its start recorded for the worktree its agent adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_base: Option<String>,
    /// The agent settings the space had of its own, which its restore
    /// gives it again.
    #[serde(
        default,
        skip_serializing_if = "crate::agent_tiers::SpaceAgentSettings::is_empty"
    )]
    pub agent_settings: crate::agent_tiers::SpaceAgentSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Box<KeptWorktree>>,
    /// What a workspace whose preparation had yet to finish is prepared
    /// from, which a package of a space that goes on elsewhere carries in
    /// place of its worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparing: Option<Box<KeptPreparation>>,
    /// Only a package of a space that goes on elsewhere holds it, since a
    /// disposable space's own removal keeps no record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    /// Whether an agent started in the space, which may then have written
    /// to other machines: their threads hear of its removal wherever it
    /// goes on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_started: bool,
    /// The worktree the space's agent worked in, which stayed for the
    /// spaces that hold it. The restore works there again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worked_in: Option<shoal_ids::worktree_ids::WorktreeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub completed: bool,
    /// The worktrees whose worker was gone that went with the space as
    /// their last holder, each kept by a worktree removal record of its own,
    /// which the restore opens again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_worktrees: Vec<shoal_ids::worktree_ids::WorktreeId>,
}

/// The inputs of a workspace's preparation, which the machine its package
/// goes to prepares it from as a new start does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptPreparation {
    pub worktree_id: shoal_ids::worktree_ids::WorktreeId,
    pub branch: BranchName,
    pub from: PreparedBranch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_skipped: bool,
    /// The worktree takes no build outputs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_outputs: bool,
}

/// Where the branch of a prepared worktree comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreparedBranch {
    /// The worktree's creation makes it from the base.
    New,
    /// The repository's remote has it.
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptLaunch {
    #[serde(flatten)]
    pub start: super::QueuedStart,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<LaunchBlocker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignment_blockers: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<crate::priority::Priority>,
    /// Why it did not start: its start failed, or it waited for what the
    /// record cannot keep. The restore keeps such a launch failed until
    /// `shoal resume` and tells the space's coordinator. Without it, the
    /// resume of the space's agents queues the launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LaunchBlocker {
    Item(crate::forge::items::reference::ItemRef),
    Space { space: SpaceId },
}

impl KeptLaunch {
    pub fn waiting(start: super::QueuedStart) -> Self {
        Self {
            start,
            assignment_blockers: Vec::new(),
            blockers: Vec::new(),
            priority: None,
            failed: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptWorktree {
    #[serde(default, skip_serializing_if = "crate::labels::Labels::is_empty")]
    pub labels: crate::labels::Labels,
    pub checkpoint: Checkpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<super::Base>,
    /// Its branch, which restore opens whatever HEAD the checkpoint found,
    /// or where a workspace at a commit started, which restore opens
    /// without a branch.
    #[serde(flatten)]
    pub head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<crate::forge::numbers::PullNumber>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_skipped: bool,
    /// The number it takes along to another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<WorktreeNumber>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocatedRemoved {
    Here(Box<RemovedSpace>),
    Elsewhere {
        space: Box<RemovedSpace>,
        machine: Box<crate::hub::Member>,
    },
}

impl LocatedRemoved {
    pub fn space(&self) -> &RemovedSpace {
        match self {
            Self::Here(space) | Self::Elsewhere { space, .. } => space,
        }
    }
}

impl RemovedSpace {
    pub fn kept_worktree(&self) -> anyhow::Result<&KeptWorktree> {
        (self.worktree.as_deref()).with_context(|| format!("{} had no worktree", self.space_id))
    }

    pub fn kept_worktree_mut(&mut self) -> anyhow::Result<&mut KeptWorktree> {
        let id = &self.space_id;
        (self.worktree.as_deref_mut()).with_context(|| format!("{id} had no worktree"))
    }

    pub fn repository(&self) -> anyhow::Result<&RepositoryId> {
        (self.repository_id.as_ref())
            .with_context(|| format!("{} belonged to no repository", self.space_id))
    }

    pub fn has_session(&self) -> bool {
        self.agents
            .iter()
            .any(|agent| agent.record.session.is_some())
            || self.last_sessions.iter().any(|last| last.session.is_some())
    }

    /// Whether it ran an agent that saved no session to continue, which
    /// starts as a new one: a space without a worktree always ran one. An
    /// agent moved from another machine reported its session there.
    pub fn saved_no_session(&self) -> bool {
        let ran = !self.agents.is_empty() || !self.last_sessions.is_empty();
        let moved = self.agents.iter().any(|agent| agent.record.moved)
            || self.last_sessions.iter().any(|last| last.moved);
        !self.has_session() && !moved && (ran || !self.had_worktree())
    }

    /// Whether its agent worked in a worktree: one its record keeps, or one
    /// that stayed for the spaces that hold it.
    pub fn had_worktree(&self) -> bool {
        self.worktree.is_some() || self.worked_in.is_some()
    }

    /// Whether it had no worktree and saved nothing of its agent, which such
    /// a space always runs, so its restore starts a new one. An agent saved
    /// without a session continues as its resume command or latest session
    /// does.
    pub fn saved_no_agent(&self) -> bool {
        !self.had_worktree() && self.agents.is_empty() && self.last_sessions.is_empty()
    }

    pub fn is_copy(&self) -> bool {
        self.agents
            .iter()
            .any(|agent| agent.record.copied.is_some())
            || self.last_sessions.iter().any(|last| last.copied.is_some())
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoredSpace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub space: super::Space,
    pub removed: RemovedSpace,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::CarriedSessionFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Set for a space taken over from the package the hub kept of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_over: Option<TakenOver>,
}

/// What a takeover continued a space from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TakenOver {
    /// When the machine the space left built the package.
    pub packaged_at: crate::time::UnixTime,
    pub from: ContinuedFrom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "copy")]
pub enum ContinuedFrom {
    /// The package, which holds the branch as pushed, or a space without a
    /// branch.
    Package,
    /// The package, since the branch as pushed could not be read.
    Unchecked { error: String },
    /// The branch as pushed, which holds the package's HEAD or diverged
    /// from it. The checkpoint `kept` keeps the package's commits and files
    /// that the branch lacks.
    PushedBranch {
        branch: BranchName,
        commit: CommitId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<shoal_ids::checkpoint_numbers::CheckpointNumber>,
    },
}
