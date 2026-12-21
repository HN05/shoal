use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};

use super::{Forwarding, Target};
use crate::config::hooks::HookKind;
use crate::forge::numbers::PullNumber;
use crate::space_names::SpaceSelector;
use shoal_ids::checkpoint_numbers::CheckpointNumber;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewBranch {
    Named(String),
    /// `pr-<number>`, which pushes to the head branch of the fork PR the
    /// workspace is at.
    PullHead,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMethod {
    OpenBranch {
        path: Option<std::path::PathBuf>,
        repository: crate::repository::Selector,
        branch: String,
        git_profile: Option<String>,
        base: Option<String>,
        /// The space it goes below; `None` is the caller's own.
        parent: Option<SpaceSelector>,
        /// Apply only when opening creates a new worktree.
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
    },
    CreateWorkspace {
        path: Option<std::path::PathBuf>,
        repository: crate::repository::Selector,
        name: String,
        base: Option<String>,
        git_profile: Option<String>,
        /// The space it goes below; `None` is the caller's own.
        parent: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
    },
    ReopenWorkspace {
        workspace: SpaceSelector,
    },
    CreateChild {
        parent: SpaceSelector,
        name: String,
        base: Option<String>,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
    },
    CreateCommitWorkspace {
        repository: crate::repository::Selector,
        parent: Option<SpaceSelector>,
        start: CommitStart,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
    },
    /// Open PR `url`'s `head` in a workspace at a commit: the one made for
    /// or linked to the PR, moved to the new head, else a new one below
    /// `parent`, or else below the caller's own space.
    OpenPullHead {
        repository: crate::repository::Selector,
        url: crate::forge::items::reference::ItemRef,
        head: PullHead,
        parent: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
    },
    /// Add a worktree that starts as `start` says for `space`, else for the
    /// caller's own space. The space takes on `issue` first, as `claim`
    /// says. A space that works in a worktree writes and holds the new one
    /// while its agent goes on working where it does. A space without a
    /// repository holds it too, in `repository`, else in a copy's source's,
    /// else in the registered one `directory` lies in. A chat works in it,
    /// preparing it with `env` as [`super::OperationMethod::StartOperation`]
    /// takes it, and its agent restarts there once its turn ends. Answers
    /// with [`super::Body::WorkspaceStarted`].
    AddWorktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<std::path::PathBuf>,
        start: WorktreeStart,
        /// Where the worktree goes, on the space's machine; a directory
        /// named after the branch in the repository's workspaces directory
        /// otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<std::path::PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issue: Option<crate::forge::items::reference::ItemInput>,
        #[serde(default, skip_serializing_if = "crate::links::issue::Claim::is_sole")]
        claim: crate::links::issue::Claim,
        #[serde(default, skip_serializing_if = "CreationOptions::is_default")]
        options: CreationOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<std::collections::BTreeMap<String, String>>,
    },
    AdoptWorkspace {
        repository: crate::repository::Selector,
        path: std::path::PathBuf,
        copy: bool,
    },
    RenameBranch {
        workspace: SpaceSelector,
        branch: String,
    },
    CreateBranch {
        workspace: SpaceSelector,
        branch: NewBranch,
    },
    UntrackedWorktrees,
    CheckBaseWorkspace {
        workspace: SpaceSelector,
        base: String,
    },
    SetBaseWorkspace {
        workspace: SpaceSelector,
        base: Option<String>,
    },
    InspectWorkspace {
        workspace: SpaceSelector,
        /// A worktree `workspace` writes, which it acts in in place of the
        /// one it works in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
    },
    CopyOrigin {
        source: CopySource,
    },
    /// The workspace record once its worktree is verified as its own, and
    /// with `on_branch` that it is on its recorded branch. The CLI asks
    /// before it changes Git state through it.
    VerifyWorkspace {
        workspace: SpaceSelector,
        on_branch: bool,
    },
    /// Fast-forward the workspace recorded on `branch` to the fetched
    /// `origin/<branch>`, refusing a worktree that is not the recorded one on it.
    FastForwardWorkspace {
        workspace: SpaceSelector,
        branch: BranchName,
    },
    /// Commit the revert of `merged`'s merge with `message` on `start`,
    /// the workspace's HEAD before the revert began, unless an earlier
    /// request committed it there.
    RevertMerge {
        workspace: SpaceSelector,
        merged: crate::forge::items::revert::MergeFacts,
        message: String,
        start: shoal_refs::CommitId,
    },
    RefreshWorkspace {
        workspace: SpaceSelector,
    },
    /// Keep where an agent of the workspace keeps its configuration, the
    /// [`AGENT_CONFIG_VARIABLES`](crate::env::AGENT_CONFIG_VARIABLES) it runs
    /// with, before Shoal trusts the workspace there. The repository's
    /// removal or move cleans the entries.
    KeepAgentEnvironment {
        workspace: SpaceSelector,
        environment: std::collections::BTreeMap<String, String>,
    },
    /// Create the worktree the recorded workspace is still to get, as its
    /// preparation does first, answering with the workspace it leaves.
    CreatePendingWorktree {
        workspace: SpaceSelector,
        /// A worktree `workspace` writes, which it acts in in place of the
        /// one it works in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
    },
    WorkspaceHook {
        workspace: SpaceSelector,
        /// A worktree `workspace` writes, which it acts in in place of the
        /// one it works in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<shoal_ids::worktree_ids::WorktreeId>,
        kind: HookKind,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CreationOptions {
    /// The new workspace's name, which otherwise derives from what it is
    /// created for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<crate::space_names::SpaceName>,
    /// Skip setup and the hooks around it until `shoal setup` runs them.
    /// The seed clone still happens.
    #[serde(default)]
    pub skip_setup: bool,
    /// Nothing in it is worth keeping: every removal deletes it whatever it
    /// holds, without asking or keeping a checkpoint, and deletes its branch.
    #[serde(default)]
    pub disposable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<crate::priority::Priority>,
}

impl CreationOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Where a worktree [`WorkspaceMethod::AddWorktree`] adds starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeStart {
    /// A new branch from `base`: `branch`, else the one the issue the space
    /// takes on names, else the one the space's linked issue names.
    Branch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    /// The commit a Git revision names, with no branch.
    At(String),
    /// A copy of `source`'s files on a new branch: `branch`, else the one
    /// the issue the space takes on names, else one named after the copied
    /// workspace's.
    Copy {
        source: CopySource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    /// The linked worktree at this path, which Shoal takes over in place,
    /// keeping its files and Git settings and skipping setup.
    Adopt(std::path::PathBuf),
    /// A copy of the files of the linked worktree at `path`, which Shoal
    /// does not own, on a new branch: `branch`, else one named after the
    /// worktree's.
    CopyLinked {
        path: std::path::PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommitStart {
    /// A revision as `--base` names it; `None` for the default branch.
    Revision(Option<String>),
    PullHead(PullHead),
    Copy(CopySource),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopySource {
    /// The workspace's number, name or ID; a removed workspace's name or
    /// ID only with `checkpoint`.
    pub workspace: SpaceSelector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopyOrigin {
    pub workspace: shoal_ids::space_ids::SpaceId,
    pub repository: shoal_ids::repository_ids::RepositoryId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PullHead {
    pub number: PullNumber,
    pub reference: String,
    pub commit: CommitId,
    /// The fetched ref of the PR's base branch, which the workspace's diff
    /// compares with, so it shows the PR's changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl WorkspaceMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::UntrackedWorktrees
            | Self::CheckBaseWorkspace { .. }
            | Self::InspectWorkspace { .. }
            | Self::CopyOrigin { .. } => true,
            Self::OpenBranch { .. }
            | Self::CreateWorkspace { .. }
            | Self::ReopenWorkspace { .. }
            | Self::CreateChild { .. }
            | Self::AddWorktree { .. }
            | Self::CreateCommitWorkspace { .. }
            | Self::OpenPullHead { .. }
            | Self::AdoptWorkspace { .. }
            | Self::RenameBranch { .. }
            | Self::CreateBranch { .. }
            | Self::SetBaseWorkspace { .. }
            | Self::VerifyWorkspace { .. }
            | Self::FastForwardWorkspace { .. }
            | Self::RevertMerge { .. }
            | Self::RefreshWorkspace { .. }
            | Self::KeepAgentEnvironment { .. }
            | Self::CreatePendingWorktree { .. }
            | Self::WorkspaceHook { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::UntrackedWorktrees
            | Self::CheckBaseWorkspace { .. }
            | Self::InspectWorkspace { .. }
            | Self::CopyOrigin { .. }
            | Self::VerifyWorkspace { .. } => true,
            Self::OpenBranch { .. }
            | Self::CreateWorkspace { .. }
            | Self::ReopenWorkspace { .. }
            | Self::CreateChild { .. }
            | Self::AddWorktree { .. }
            | Self::CreateCommitWorkspace { .. }
            | Self::OpenPullHead { .. }
            | Self::AdoptWorkspace { .. }
            | Self::RenameBranch { .. }
            | Self::CreateBranch { .. }
            | Self::SetBaseWorkspace { .. }
            | Self::FastForwardWorkspace { .. }
            | Self::RevertMerge { .. }
            | Self::RefreshWorkspace { .. }
            | Self::KeepAgentEnvironment { .. }
            | Self::CreatePendingWorktree { .. }
            | Self::WorkspaceHook { .. } => false,
        }
    }
}

impl WorkspaceMethod {
    /// A request about a workspace's state goes to its machine. A creation,
    /// a listing, and what the caller's execution reads stay with the caller.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ReopenWorkspace { .. }
            | Self::RenameBranch { .. }
            | Self::CreateBranch { .. }
            | Self::SetBaseWorkspace { .. }
            | Self::CheckBaseWorkspace { .. }
            | Self::InspectWorkspace { .. }
            | Self::FastForwardWorkspace { .. }
            | Self::RevertMerge { .. }
            | Self::RefreshWorkspace { .. }
            | Self::AddWorktree { .. } => Forwarding::Online,
            Self::OpenBranch { .. }
            | Self::CreateWorkspace { .. }
            | Self::CreateChild { .. }
            | Self::CreateCommitWorkspace { .. }
            | Self::OpenPullHead { .. }
            | Self::AdoptWorkspace { .. }
            | Self::UntrackedWorktrees
            | Self::CopyOrigin { .. }
            | Self::VerifyWorkspace { .. }
            | Self::KeepAgentEnvironment { .. }
            | Self::CreatePendingWorktree { .. }
            | Self::WorkspaceHook { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ReopenWorkspace { workspace }
            | Self::RenameBranch { workspace, .. }
            | Self::CreateBranch { workspace, .. }
            | Self::SetBaseWorkspace { workspace, .. }
            | Self::CheckBaseWorkspace { workspace, .. }
            | Self::InspectWorkspace { workspace, .. }
            | Self::CopyOrigin {
                source: CopySource { workspace, .. },
            }
            | Self::VerifyWorkspace { workspace, .. }
            | Self::FastForwardWorkspace { workspace, .. }
            | Self::RevertMerge { workspace, .. }
            | Self::RefreshWorkspace { workspace }
            | Self::KeepAgentEnvironment { workspace, .. }
            | Self::CreatePendingWorktree { workspace, .. }
            | Self::WorkspaceHook { workspace, .. } => Some(Target::Space(workspace)),
            // A worktree for the caller's own space is added where it runs.
            Self::AddWorktree { space, .. } => space.as_ref().map(Target::Space),
            // A creation names the space it goes below, which a start below
            // another machine's space takes where the caller runs.
            Self::OpenBranch { .. }
            | Self::CreateWorkspace { .. }
            | Self::CreateChild { .. }
            | Self::CreateCommitWorkspace { .. }
            | Self::OpenPullHead { .. }
            | Self::AdoptWorkspace { .. }
            | Self::UntrackedWorktrees => None,
        }
    }
}
