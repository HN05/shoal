use anyhow::{Context, Result};
use shoal_refs::{BranchName, CommitId};
use std::path::Path;

use crate::{
    fsutil::off_runtime,
    git::{
        self,
        default_branch::DefaultBranch,
        worktree::{Leftover, left::LeftFiles},
    },
    model::{Head, Workspace},
    process,
    removal::{IdleRestore, Inspection, InspectionPolicy, RemovalCheck, changed_files_preview},
};

/// The files a replica last took from its home: HEAD and a tree, or a
/// commit, of everything else.
#[derive(Debug, Clone)]
pub struct ReplicaFiles {
    pub head: CommitId,
    pub files: String,
}

impl ReplicaFiles {
    /// What the replica's sync record took, or before its first round, the
    /// snapshot it was made from.
    pub fn of(
        state: &shoal_store::State,
        worktree: &shoal_ids::worktree_ids::WorktreeId,
    ) -> Option<Self> {
        let made = crate::replicas::records::replica(state, worktree)?;
        let files = match crate::worktree_sync::records::replica(state, worktree) {
            Some(synced) => synced.tree,
            None => made.files.to_string(),
        };
        Some(Self {
            head: made.head,
            files,
        })
    }
}

pub async fn load_changed_files(check: &mut RemovalCheck, repo: &Path) -> Result<()> {
    let status = match check.disowned {
        true => read_left(&check.workspace, repo).await?.status().await?,
        false => git::status::changed_files(&check.workspace.path).await?,
    };
    (check.changed_files, check.changed_files_omitted) = changed_files_preview(&status);
    Ok(())
}

/// `replica` holds the files a replica took from its home, which are not its
/// own work.
pub async fn inspect(
    (workspace, replica): (Workspace, Option<&ReplicaFiles>),
    running_commands: usize,
    idle_restores: Vec<IdleRestore>,
    policy: InspectionPolicy,
    (repo, default_branch): (&Path, Option<&DefaultBranch>),
) -> Result<Inspection> {
    let mut inspection = Inspection {
        check: RemovalCheck {
            workspace,
            running_commands,
            processes: vec![],
            dirty: false,
            starting_files: false,
            starting_commits: false,
            changed_files: vec![],
            changed_files_omitted: 0,
            unsaved_files_archived: false,
            disowned: false,
            unpushed_commits: 0,
            branch: None,
            head: None,
            matches_default_branch: false,
            integrated: false,
        },
        default_branch: default_branch.map(|default| default.name.to_string()),
        idle_restores,
    };
    if !off_runtime::exists(&inspection.workspace.path).await? {
        return Ok(inspection);
    }
    inspect_git(&mut inspection.check, replica, repo, default_branch).await?;
    if policy == InspectionPolicy::IncludeDirectoryProcesses {
        inspection
            .load_directory_processes(&process::DirectoryUsers::default())
            .await?;
    }
    Ok(inspection)
}

/// Nothing in a disposable workspace is worth keeping, so nothing is inspected
/// for unsaved work; its branch, which removal may delete, still is, unless Git
/// disowned it.
async fn inspect_git(
    check: &mut RemovalCheck,
    replica: Option<&ReplicaFiles>,
    repo: &Path,
    default_branch: Option<&DefaultBranch>,
) -> Result<()> {
    check.disowned = disowned(&check.workspace, repo).await?.is_some();
    if check.workspace.disposable {
        if !check.disowned {
            check.branch = git::checked_out_branch(&check.workspace.path).await?;
        }
        return Ok(());
    }
    match check.disowned {
        true => inspect_left(check, repo).await,
        false => inspect_worktree(check, replica, default_branch).await,
    }
}

/// Git keeps no HEAD in a disowned worktree to read a branch or commits of.
async fn inspect_left(check: &mut RemovalCheck, repo: &Path) -> Result<()> {
    let left = read_left(&check.workspace, repo).await?;
    check.dirty = !left.status().await?.is_empty();
    Ok(())
}

async fn inspect_worktree(
    check: &mut RemovalCheck,
    replica: Option<&ReplicaFiles>,
    default_branch: Option<&DefaultBranch>,
) -> Result<()> {
    let path = &check.workspace.path;
    let git::HeadState {
        commit,
        tree,
        branch,
    } = git::head_state(path).await?;
    let status = git::status::porcelain(path).await?;
    let changed = !status.is_empty();
    let unmerged = git::status::lists_unmerged(&status);
    check.starting_files = changed
        && match replica {
            Some(replica) => holds_replica_files(path, replica, unmerged).await?,
            None => holds_starting_files_with(&check.workspace, Some(unmerged)).await?,
        };
    check.dirty = changed && !check.starting_files;
    check.branch = branch;
    check.head = Some(commit);
    // The default branch may be absent locally (workspaces created from another ref).
    let default_refs = match default_branch {
        Some(default) => git::status::default_refs(path, default).await?,
        None => Vec::new(),
    };
    check.matches_default_branch = git::status::retains(path, &default_refs, "HEAD", &tree).await?;
    // Merged changes are on the default branch even when their commits are not.
    if !check.matches_default_branch {
        let kept = kept_refs(&check.workspace, check.branch.is_none(), &default_refs);
        check.unpushed_commits = git::status::unretained_commits(path, "HEAD", &kept).await?;
        check.integrated = check.unpushed_commits > 0
            && start_branch_retains_head(
                &check.workspace,
                default_branch.map(|default| default.name.as_str()),
                &tree,
            )
            .await?;
        check.starting_commits =
            check.unpushed_commits > 0 && only_starting_commits(&check.workspace, &kept).await?;
    }
    Ok(())
}

/// Nothing was at a workspace's path when Shoal recorded it but the worktree it
/// adopted, so a `.git` link there naming an admin directory of its repository,
/// checked out at `repo`, is Git's for this workspace; a directory without one
/// is only once its identity proves it.
pub async fn disowned(workspace: &Workspace, repo: &Path) -> Result<Option<Leftover>> {
    match workspace.checkout.git_dir() {
        Some(admin_dir) => git::worktree::disowned(&workspace.path, admin_dir).await,
        None if workspace.disposable => {
            Ok(
                (git::worktree::left_by_failed_add(&workspace.path, repo).await?)
                    .then_some(Leftover::Linked),
            )
        }
        None => Ok(None),
    }
}

/// Reads against the commit the workspace's branch is at, or for a workspace at
/// a commit, the one it started at: Git no longer records which the worktree
/// had.
pub async fn read_left(workspace: &Workspace, repo: &Path) -> Result<LeftFiles> {
    let head: CommitId = match &workspace.head {
        Head::Branch(branch) => git::resolve_commit(repo, &git::local_ref(branch), git::run)
            .await
            .with_context(|| {
                format!("Git no longer lists this worktree and branch {branch} no longer exists")
            })?,
        Head::Commit(at) => at.commit.clone(),
    };
    LeftFiles::read(repo, &workspace.path, &head).await
}

/// A Git operation under way is the copy's own, and leaves an index that cannot
/// have been its starting one.
pub async fn holds_starting_files(workspace: &Workspace) -> Result<bool> {
    holds_starting_files_with(workspace, None).await
}

async fn holds_starting_files_with(workspace: &Workspace, unmerged: Option<bool>) -> Result<bool> {
    let Some(copied) = &workspace.copied_from else {
        return Ok(false);
    };
    let path = &workspace.path;
    if git::status::operation_in_progress_with(path, unmerged).await? {
        return Ok(false);
    }
    Ok(
        git::resolve_commit(path, "HEAD", git::run).await? == copied.head
            && git::checkpoint::index_tree(path).await? == copied.index
            && git::checkpoint::matches(path, copied.commit.as_str()).await?,
    )
}

/// A replica's files are its home's while it holds what it last took.
async fn holds_replica_files(path: &Path, replica: &ReplicaFiles, unmerged: bool) -> Result<bool> {
    if git::status::operation_in_progress_with(path, Some(unmerged)).await? {
        return Ok(false);
    }
    Ok(
        git::resolve_commit(path, "HEAD", git::run).await? == replica.head
            && git::checkpoint::matches(path, &replica.files).await?,
    )
}

pub(crate) async fn unkept_files(path: &Path) -> Result<String> {
    let large = git::checkpoint::large_untracked_files(path).await?;
    Ok(match large.is_empty() {
        true => "an untracked nested repository or a changed submodule".to_owned(),
        false => format!(
            "untracked files too large for a checkpoint: {}",
            large.join(", ")
        ),
    })
}

fn kept_refs<'a>(
    workspace: &'a Workspace,
    detached: bool,
    default_refs: &'a [String],
) -> Vec<&'a str> {
    let start = workspace.at().filter(|_| detached);
    default_refs
        .first()
        .map(String::as_str)
        .into_iter()
        .chain(start.map(|at| at.commit.as_str()))
        .collect()
}

async fn only_starting_commits(workspace: &Workspace, kept: &[&str]) -> Result<bool> {
    let Some(copied) = &workspace.copied_from else {
        return Ok(false);
    };
    let mut kept = kept.to_vec();
    kept.push(copied.head.as_str());
    Ok(git::status::unretained_commits(&workspace.path, "HEAD", &kept).await? == 0)
}

async fn start_branch_retains_head(
    workspace: &Workspace,
    default_branch: Option<&str>,
    tree: &str,
) -> Result<bool> {
    let Some(name) = start_branch(workspace).filter(|name| Some(*name) != default_branch) else {
        return Ok(false);
    };
    let Some(reference) = git::status::local_branch(&workspace.path, &name.into()).await? else {
        return Ok(false);
    };
    git::status::retains(&workspace.path, &[reference], "HEAD", tree).await
}

fn start_branch(workspace: &Workspace) -> Option<&str> {
    let branch = match &workspace.base_worktree {
        Some(base) => base.worktree.branch.as_ref().map(BranchName::as_str)?,
        None => workspace
            .checkout
            .base_ref()?
            .strip_prefix(git::LOCAL_REFS)?,
    };
    (workspace.branch().map(BranchName::as_str) != Some(branch)).then_some(branch)
}
