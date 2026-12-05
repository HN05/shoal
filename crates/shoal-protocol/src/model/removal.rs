//! Removed spaces and what removal leaves: kept branches and worktrees
//! no workspace owns.
use super::{Checkpoint, Head, OpenedWorkspace, SpaceLinks, SpaceRef};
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
    /// The work a new workspace's agent waited for is done, and its
    /// worktree builds on that work's branch.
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
    /// None for a chat without a repository.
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
    /// The launch of its agent that waited in the queue when its package
    /// for a hand-over was built, which the restore that opens the space
    /// queues again behind its preparation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<super::QueuedStart>,
    pub cause: EventCause,
    pub removed_at: crate::time::UnixTime,
    pub expires_at: crate::time::UnixTime,
    /// What only its kind keeps.
    #[serde(flatten)]
    pub kind: RemovedKind,
}

/// What a removal keeps of a space of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RemovedKind {
    Chat {
        chat: Box<KeptChat>,
    },
    /// Its fields sit beside the shared ones, as in the records workspaces
    /// had before chats had any.
    Workspace(Box<KeptWorkspace>),
}

/// What a removal keeps of a chat only: how its agent ran, and where; the
/// record's agents and last sessions keep the agent itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptChat {
    /// The mode its agent ran in, which its restore keeps.
    pub mode: crate::config::modes::ModeName,
    /// The permissions `--permission` gave its agent.
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The workspace whose worktree it ran in; none for a chat in the
    /// registered checkout or without a repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<super::WorkspaceRef>,
    /// The `root_dir` a chat without a repository ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<std::path::PathBuf>,
}

/// What a removal keeps of a workspace only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeptWorkspace {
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
    /// The review queued or running as a package of it that goes on
    /// elsewhere was written, which its restore queues again; a removal
    /// keeps none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_review: Option<crate::reviews::CarriedReview>,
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
    /// What it keeps as a workspace; `None` for a chat.
    pub fn workspace(&self) -> Option<&KeptWorkspace> {
        match &self.kind {
            RemovedKind::Workspace(workspace) => Some(workspace),
            RemovedKind::Chat { .. } => None,
        }
    }

    /// What it keeps as a chat; `None` for a workspace.
    pub fn chat(&self) -> Option<&KeptChat> {
        match &self.kind {
            RemovedKind::Chat { chat } => Some(chat),
            RemovedKind::Workspace(_) => None,
        }
    }

    /// What it keeps as a workspace, which a chat refuses.
    pub fn kept_workspace(&self) -> anyhow::Result<&KeptWorkspace> {
        (self.workspace()).with_context(|| format!("{} was not a workspace", self.space_id))
    }

    /// [`Self::kept_workspace`], to change.
    pub fn kept_workspace_mut(&mut self) -> anyhow::Result<&mut KeptWorkspace> {
        match &mut self.kind {
            RemovedKind::Workspace(workspace) => Ok(workspace),
            RemovedKind::Chat { .. } => anyhow::bail!("{} was not a workspace", self.space_id),
        }
    }

    /// Its repository, which a chat without one refuses.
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
    /// starts as a new one: a chat always ran one. An agent moved from
    /// another machine reported its session there.
    pub fn saved_no_session(&self) -> bool {
        let ran = !self.agents.is_empty() || !self.last_sessions.is_empty();
        let moved = self.agents.iter().any(|agent| agent.record.moved)
            || self.last_sessions.iter().any(|last| last.moved);
        !self.has_session() && !moved && (ran || self.chat().is_some())
    }

    /// Whether it is a chat that saved nothing of its agent, which a chat
    /// always runs, so its restore starts a new one. An agent saved without
    /// a session continues as its resume command or latest session does.
    pub fn saved_no_agent(&self) -> bool {
        self.chat().is_some() && self.agents.is_empty() && self.last_sessions.is_empty()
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

/// A space `shoal restore` opened again from its removal record.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RestoredSpace {
    Workspace(Box<RestoredWorkspace>),
    Chat(Box<RestoredChat>),
}

impl RestoredSpace {
    /// The ID of the space it opened.
    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace(restored) => &restored.opened.workspace.id,
            Self::Chat(restored) => &restored.chat.id,
        }
    }

    /// What its caller is warned of.
    pub fn warnings_mut(&mut self) -> &mut Vec<String> {
        match self {
            Self::Workspace(restored) => &mut restored.warnings,
            Self::Chat(restored) => &mut restored.warnings,
        }
    }
}

/// A chat `shoal restore` recorded again from its removal record, stopped,
/// with its stopped agent and last session saved; the caller links its PRs
/// and restores its agent.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoredChat {
    pub chat: super::Space,
    pub removed: RemovedSpace,
    /// The session files the daemon kept with the removal record, which
    /// the caller puts in place and then deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::CarriedSessionFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// A workspace `shoal restore` opened again from its removal record; the
/// caller sets it up and links its PRs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoredWorkspace {
    pub opened: OpenedWorkspace,
    pub removed: RemovedSpace,
    /// The session files the daemon kept with the removal record, which
    /// the caller puts in place and then deletes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_files: Vec<crate::transcripts::CarriedSessionFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}
