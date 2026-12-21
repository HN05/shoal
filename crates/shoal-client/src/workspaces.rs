use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::status::Inspection;
use std::{collections::BTreeMap, path::PathBuf};

use anyhow::Result;
use shoal_protocol::forge::items::revert::MergeFacts;
use shoal_refs::CommitId;

use crate::connection::{Daemon, Prepared, call, pages, request};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    config::hooks::HookKind,
    model::{Refreshed, UntrackedWorktree, Workspace},
    protocol::{
        CommitStart, CopyOrigin, CopySource, CreationOptions, WorkspaceMethod,
        operations::StartedWorkspace,
    },
    repository::Selector,
};

pub fn inspect(workspace: SpaceSelector) -> Prepared<Inspection> {
    inspect_in(workspace, None)
}

/// [`inspect`], of `worktree` as the space `workspace` reaches it in place
/// of the worktree it works in, when given.
pub fn inspect_in(workspace: SpaceSelector, worktree: Option<WorktreeId>) -> Prepared<Inspection> {
    Prepared::new(WorkspaceMethod::InspectWorkspace {
        workspace,
        worktree,
    })
}

pub fn copy_origin(source: CopySource) -> Prepared<CopyOrigin> {
    Prepared::new(WorkspaceMethod::CopyOrigin { source })
}

pub async fn create_at_commit(
    daemon: &impl Daemon,
    repository: Selector,
    parent: Option<SpaceSelector>,
    start: CommitStart,
    options: CreationOptions,
) -> Result<Workspace> {
    let method = WorkspaceMethod::CreateCommitWorkspace {
        repository,
        parent,
        start,
        options,
    };
    request(daemon, method).await
}

pub async fn adopt(
    daemon: &impl Daemon,
    repository: Selector,
    path: PathBuf,
    copy: bool,
) -> Result<Workspace> {
    let method = WorkspaceMethod::AdoptWorkspace {
        repository,
        path,
        copy,
    };
    request(daemon, method).await
}

pub fn rename_branch(workspace: SpaceSelector, branch: String) -> Prepared<Workspace> {
    Prepared::new(WorkspaceMethod::RenameBranch { workspace, branch })
}

pub fn create_branch(
    workspace: SpaceSelector,
    branch: shoal_protocol::protocol::NewBranch,
) -> Prepared<Workspace> {
    Prepared::new(WorkspaceMethod::CreateBranch { workspace, branch })
}

pub fn check_base(workspace: SpaceSelector, base: String) -> Prepared<()> {
    Prepared::new(WorkspaceMethod::CheckBaseWorkspace { workspace, base })
}

/// Build `workspace` on the workspace `base`, or on the default branch
/// without one.
pub fn set_base(workspace: SpaceSelector, base: Option<String>) -> Prepared<Workspace> {
    Prepared::new(WorkspaceMethod::SetBaseWorkspace { workspace, base })
}

/// `workspace`, once its worktree is verified as its own, and on its branch
/// when `on_branch`.
pub async fn verify(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    on_branch: bool,
) -> Result<Workspace> {
    request(
        daemon,
        WorkspaceMethod::VerifyWorkspace {
            workspace,
            on_branch,
        },
    )
    .await
}

/// Fast-forward `workspace` to `branch`; whether it moved.
pub async fn fast_forward(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    branch: String,
) -> Result<bool> {
    request(
        daemon,
        WorkspaceMethod::FastForwardWorkspace {
            workspace,
            branch: branch.into(),
        },
    )
    .await
}

pub async fn revert_merge(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    merged: MergeFacts,
    (message, start): (String, CommitId),
) -> Result<()> {
    let method = WorkspaceMethod::RevertMerge {
        workspace,
        merged,
        message,
        start,
    };
    request(daemon, method).await
}

pub fn refresh(workspace: SpaceSelector) -> Prepared<Refreshed> {
    Prepared::new(WorkspaceMethod::RefreshWorkspace { workspace })
}

pub async fn untracked_worktrees(daemon: &impl Daemon) -> Result<Vec<UntrackedWorktree>> {
    pages(daemon, WorkspaceMethod::UntrackedWorktrees).await
}

/// Keep where an agent of `workspace` keeps its configuration, the agent
/// config variables it runs with, inherited ones included, for the
/// repository's removal or move.
pub async fn keep_agent_environment(
    daemon: &impl Daemon,
    workspace: &SpaceId,
    environment: BTreeMap<String, String>,
) -> Result<()> {
    call(
        daemon,
        WorkspaceMethod::KeepAgentEnvironment {
            workspace: SpaceSelector::id(workspace),
            environment,
        },
    )
    .await?;
    Ok(())
}

/// Add a worktree on a new branch `branch`, from `base`, that `space`
/// writes and holds.
pub fn add_worktree(added: AddedWorktree) -> Prepared<StartedWorkspace> {
    let AddedWorktree {
        space,
        repository,
        directory,
        branch,
        base,
        path,
        git_profile,
        issue,
        claim,
        options,
        env,
    } = added;
    Prepared::new(WorkspaceMethod::AddWorktree {
        space,
        repository,
        directory,
        branch,
        base,
        path,
        git_profile,
        issue,
        claim,
        options,
        env,
    })
}

/// A worktree on a new branch for `space`, else for the caller's own
/// space. The branch is `branch`, else the one an issue names, and starts
/// from `base`. The space takes on `issue` as `claim` says. A space without
/// a repository adds it in `repository`, else in the one `directory` lies
/// in. A chat prepares it
/// with `env`.
#[derive(Debug, Clone)]
pub struct AddedWorktree {
    pub space: Option<SpaceSelector>,
    pub repository: Option<Selector>,
    pub directory: Option<PathBuf>,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub path: Option<PathBuf>,
    pub git_profile: Option<String>,
    pub issue: Option<shoal_protocol::forge::items::reference::ItemInput>,
    pub claim: shoal_protocol::links::issue::Claim,
    pub options: CreationOptions,
    pub env: Option<BTreeMap<String, String>>,
}

/// Create the worktree the recorded `workspace` is still to get, or
/// `worktree` that space writes in place of its own, returning the workspace
/// it leaves.
pub async fn create_pending_worktree(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    worktree: Option<WorktreeId>,
) -> Result<Workspace> {
    let method = WorkspaceMethod::CreatePendingWorktree {
        workspace,
        worktree,
    };
    request(daemon, method).await
}

/// The hook of `kind` of `workspace`'s worktree, or of `worktree` that
/// space writes in place of its own.
pub async fn hook(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    worktree: Option<WorktreeId>,
    kind: HookKind,
) -> Result<Option<PathBuf>> {
    let method = WorkspaceMethod::WorkspaceHook {
        workspace,
        worktree,
        kind,
    };
    request(daemon, method).await
}
