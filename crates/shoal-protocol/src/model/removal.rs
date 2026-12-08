//! Removed spaces and what removal leaves: kept branches and worktrees
//! no workspace owns.
use super::{Checkpoint, Head, SpaceLinks, SpaceRef};
use crate::space_names::SpaceName;
use anyhow::Context as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

shoal_states::states!(EventCause {
    Manual => "manual",
    Idle => "idle",
    Issue => "issue",
    Pr => "pr",
    Completion => "completion",
    MissingDirectory => "missing_directory",
    /// Free disk space fell below the configured cleanup threshold.
    DiskSpace => "disk_space",
    /// The branch merged into the default branch and the workspace stayed idle.
    Merged => "merged",
    /// The base workspace was removed and its own took its place, or, in
    /// earlier versions, the parent workspace.
    Removed => "removed",
    /// The workspace's parent was removed, which takes its children first.
    Parent => "parent",
    /// The space's repository was removed, which takes its spaces first.
    Repository => "repository",
    /// An ancestor of the workspace finished its assignment with cleanup.
    ParentCompletion => "parent_completion",
    /// The space could not start, so Shoal forgot it at once.
    StartFailed => "start_failed",
    /// In earlier versions, the work a new workspace's agent waited for was
    /// done, and its worktree built on that work's branch.
    Blocker => "blocker",
    /// A space above absorbed the space's parent or base, whose work it
    /// took over.
    Absorbed => "absorbed",
});

/// A Git worktree under a repository's Shoal directory that no workspace owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UntrackedWorktree {
    pub repository_id: RepositoryId,
    pub path: std::path::PathBuf,
}

/// A branch removal kept because only it has some commits: none of them is on
/// a remote or the default branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptBranch {
    pub repository_id: RepositoryId,
    /// The repository's name, or its path when it has none.
    pub repository: String,
    pub branch: BranchName,
    /// The commit removal left the branch on.
    pub head: CommitId,
    pub kept_at: crate::time::UnixTime,
    /// Commits only this branch has.
    pub unpushed_commits: u64,
    pub committed_at: crate::time::UnixTime,
    pub subject: String,
}

/// A kept branch to delete, at the commit the user saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchTarget {
    pub repository_id: RepositoryId,
    pub branch: BranchName,
    pub head: CommitId,
}

/// What `shoal restore` recreates of a removed space until `expires_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RemovedSpace {
    /// Named as removal records and exports of workspaces have always
    /// named it.
    #[serde(rename = "workspace_id")]
    pub space_id: SpaceId,
    /// None for a space without a repository.
    pub repository_id: Option<RepositoryId>,
    pub name: SpaceName,
    /// The space it was below, which a restore puts it below again while
    /// that takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SpaceRef>,
    pub links: SpaceLinks,
    /// Agents stopped by the removal or before it, which `shoal restore`
    /// continues once the space is restored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<crate::executions::StoppedAgent>,
    /// The last sessions of agents, which `shoal restore` continues once the
    /// space is restored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub last_sessions: Vec<crate::executions::LastSession>,
    /// The agents' session files an import carried, which the daemon keeps
    /// until the restore that opens the space puts them in place with its
    /// settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::SessionFile>,
    /// The launch of its agent that had yet to start when the record was
    /// made, which the restore that opens the space keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<KeptLaunch>,
    pub cause: EventCause,
    pub removed_at: crate::time::UnixTime,
    pub expires_at: crate::time::UnixTime,
    /// The mode its agent ran in, which its restore keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// The permissions `--permission` gave its agent.
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The `root_dir` a space without a repository ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<std::path::PathBuf>,
    /// What it keeps of its worktree; none for a space without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Box<KeptWorktree>>,
}

/// The launch of a space's agent that had yet to start, as a removal record
/// keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptLaunch {
    #[serde(flatten)]
    pub start: super::QueuedStart,
    /// Why it did not start: its start failed, or it waited for what the
    /// record cannot keep. The restore keeps such a launch failed until
    /// `shoal resume` and tells the space's coordinator. Without it, the
    /// resume of the space's agents queues the launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

impl KeptLaunch {
    /// One that waits for the resume of the space's agents.
    pub fn waiting(start: super::QueuedStart) -> Self {
        Self {
            start,
            failed: None,
        }
    }
}

/// What a removal keeps of a space's worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptWorktree {
    /// The checkpoint taken at removal.
    pub checkpoint: Checkpoint,
    /// What it was created from; none when it was removed before its
    /// creation recorded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<super::Base>,
    /// Its branch, which restore opens whatever HEAD the checkpoint found,
    /// or where a workspace at a commit started, which restore opens
    /// without a branch.
    #[serde(flatten)]
    pub head: Head,
    /// The fork's PR its branch builds on, which its restore keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<crate::forge::numbers::PullNumber>,
    /// Whether it was created without setup, which its restore skips too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup_skipped: bool,
}

/// A removed space's record and where it is kept: here, or on another
/// joined machine, which the hub lists as keeping it.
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
    /// The removed space's record.
    pub fn space(&self) -> &RemovedSpace {
        match self {
            Self::Here(space) | Self::Elsewhere { space, .. } => space,
        }
    }
}

impl RemovedSpace {
    /// What it keeps of its worktree, which a space without one refuses.
    pub fn kept_worktree(&self) -> anyhow::Result<&KeptWorktree> {
        (self.worktree.as_deref()).with_context(|| format!("{} had no worktree", self.space_id))
    }

    /// [`Self::kept_worktree`], to change.
    pub fn kept_worktree_mut(&mut self) -> anyhow::Result<&mut KeptWorktree> {
        let id = &self.space_id;
        (self.worktree.as_deref_mut()).with_context(|| format!("{id} had no worktree"))
    }

    /// Its repository, which a space without one refuses.
    pub fn repository(&self) -> anyhow::Result<&RepositoryId> {
        (self.repository_id.as_ref())
            .with_context(|| format!("{} belonged to no repository", self.space_id))
    }

    /// Whether one of its agents reported a session to continue.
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
        !self.has_session() && !moved && (ran || self.worktree.is_none())
    }

    /// Whether it had no worktree and saved nothing of its agent, which such
    /// a space always runs, so its restore starts a new one. An agent saved
    /// without a session continues as its resume command or latest session
    /// does.
    pub fn saved_no_agent(&self) -> bool {
        self.worktree.is_none() && self.agents.is_empty() && self.last_sessions.is_empty()
    }

    /// Whether it is a copy of another space, whose agents start from forks
    /// of the original's sessions.
    pub fn is_copy(&self) -> bool {
        self.agents
            .iter()
            .any(|agent| agent.record.copied.is_some())
            || self.last_sessions.iter().any(|last| last.copied.is_some())
    }
}

/// A space `shoal restore` opened again from its removal record, with the
/// worktree it reopened when it had one, and its stopped agent and last
/// session saved; the caller sets the worktree up, links its PRs and
/// restores its agents.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoredSpace {
    pub space: super::Space,
    pub removed: RemovedSpace,
    /// The session files the daemon kept with the removal record, which
    /// the caller puts in place and then deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::CarriedSessionFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}
