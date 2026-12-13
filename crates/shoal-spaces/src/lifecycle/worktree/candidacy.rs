//! The worktree's part of cleanup candidacy: its commands and leases, its
//! Git state and files, and the processes working in it.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    fsutil::off_runtime,
    git::{
        self,
        default_branch::{DefaultBranch, DefaultBranchLookup},
    },
    model::{Checkout, CheckpointCause, CleanupReason, Workspace, Worktree},
    process,
    removal::{IdleRestore, Inspection, InspectionPolicy, RemovalCheck},
    {
        cleanup::{Rule, Tree},
        workspace::ownership::CommonDir,
    },
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use std::{collections::HashMap, path::Path};

async fn has_own_commits(workspace: &Workspace) -> Result<bool> {
    let Checkout::Created { base, .. } = &workspace.checkout else {
        return Ok(false);
    };
    Ok(git::status::commits_since(&workspace.path, base.commit.as_str()).await? > 0)
}

async fn worktree_cleanup_reason(check: &RemovalCheck) -> Result<Option<CleanupReason>> {
    Ok(if !off_runtime::is_dir(&check.workspace.path).await? {
        Some(CleanupReason::MissingDirectory)
    } else if check.dirty {
        Some(CleanupReason::Dirty)
    } else if !check.commits_kept() {
        Some(CleanupReason::Unpushed {
            commits: check.unpushed_commits,
        })
    } else if check.running_commands > 0 {
        Some(CleanupReason::RunningCommands)
    } else if !check.processes.is_empty() {
        Some(CleanupReason::DirectoryProcesses {
            processes: check.processes.clone(),
        })
    } else {
        None
    })
}

/// Leaves out the wrappers waiting to restore the idle agents of
/// `executions`.
async fn directory_in_use(
    path: &Path,
    executions: &CleanupExecutions,
    users: &process::DirectoryUsers,
) -> Result<bool> {
    let wrappers = crate::removal::wrappers(&executions.idle);
    Ok(!users.activity_except(path, &wrappers).await?.is_empty())
}

/// The repository's shared Git directory and the default branch, `None`
/// while that does not resolve. A removal, which inspects its worktree
/// several times, reads them once.
pub struct Baseline {
    common_dir: CommonDir,
    default_branch: Option<DefaultBranch>,
}

impl Baseline {
    pub fn common_dir(&self) -> &CommonDir {
        &self.common_dir
    }
}

pub struct CleanupExecutions {
    /// Those other than the idle restores, which keep the workspace.
    running: usize,
    /// The restores of idle agents, with those a removal stopped.
    idle: Vec<IdleRestore>,
}

async fn head(path: &Path) -> Result<String> {
    git::revision(path, "HEAD", git::run).await
}

impl Spaces {
    pub async fn inspect_removal(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        policy: InspectionPolicy,
        executions: CleanupExecutions,
    ) -> Result<Inspection> {
        let baseline = self.inspection_baseline(daemon, &workspace).await?;
        (self.inspect_removal_against(workspace, policy, executions, &baseline)).await
    }

    pub async fn inspection_baseline(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<Baseline> {
        let common_dir = self.common_dir(daemon, workspace).await?;
        let default_branch =
            git::default_branch::locate(common_dir.checkout(), DefaultBranchLookup::Cached)
                .await
                .ok();
        Ok(Baseline {
            common_dir,
            default_branch,
        })
    }

    pub async fn inspect_removal_against(
        &self,
        workspace: Workspace,
        policy: InspectionPolicy,
        executions: CleanupExecutions,
        baseline: &Baseline,
    ) -> Result<Inspection> {
        if off_runtime::exists(&workspace.path).await? {
            self.verify_removed_worktree(&workspace, &baseline.common_dir)
                .await?;
        }
        crate::inspection::inspect(
            workspace,
            executions.running,
            executions.idle,
            policy,
            (
                baseline.common_dir.checkout(),
                baseline.default_branch.as_ref(),
            ),
        )
        .await
    }

    /// Tells the restores of idle agents, which keep it from no cleanup,
    /// from the others. `cancelled` are the idle restores a removal stopped,
    /// whose records and exiting wrappers it still disregards.
    pub async fn cleanup_executions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        cancelled: &[IdleRestore],
    ) -> Result<CleanupExecutions> {
        let mut executions = CleanupExecutions {
            running: self.workspace_execution_count(id).await?,
            idle: cancelled.to_vec(),
        };
        let idle = daemon.agents().idle_restores(id).await?;
        // Only the execution of an idle restore needs its details, and only
        // a waiting wrapper has one.
        let mut wrappers = HashMap::new();
        if !idle.is_empty() && executions.running > 0 {
            for execution in self.workspace_executions(id).await? {
                if idle.contains(&execution.id) {
                    executions.running -= 1;
                    wrappers.insert(execution.id, execution.wrapper);
                }
            }
        }
        executions.idle.extend(idle.into_iter().map(|execution| {
            IdleRestore {
                wrapper: wrappers
                    .remove(&execution)
                    .flatten()
                    .map(|wrapper| wrapper.pid),
                execution,
            }
        }));
        Ok(executions)
    }

    /// HEAD, or the first reason the worktree keeps the workspace. Inspects
    /// under `FileAccess::checked`: commands and leases, Git state, then the
    /// processes in it, read from `users`, since Git state rules out most
    /// worktrees. `cancelled` are the restores a removal stopped.
    pub async fn idle_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Result<String, CleanupReason>> {
        let path = workspace.path.clone();
        let inspected = async {
            let executions = self
                .cleanup_executions(daemon, &workspace.id, cancelled)
                .await?;
            if let Some(reason) = usage_reason(&executions) {
                return Ok(Err(reason));
            }
            let mut check =
                (self.inspect_removal(daemon, workspace, InspectionPolicy::GitOnly, executions))
                    .await?;
            if let Some(reason) = worktree_cleanup_reason(&check).await? {
                return Ok(Err(reason));
            }
            check.load_directory_processes(users).await?;
            if let Some(reason) = worktree_cleanup_reason(&check).await? {
                return Ok(Err(reason));
            }
            Ok(Ok(head(&path).await?))
        };
        self.file_access
            .checked(&self.notifications, &path, inspected)
            .await
    }

    /// HEAD, inspected under `FileAccess::checked`. `None` unless the
    /// worktree is unused, merged into the default branch, with no Git
    /// operation under way, no workspace stacked on it, and any unsaved
    /// files left over from merged work. `cancelled` are the restores a
    /// removal stopped, and `users` gives the processes in the worktree.
    pub async fn merged_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        agent_blocked: bool,
        cancelled: &[IdleRestore],
        users: &process::DirectoryUsers,
    ) -> Result<Option<String>> {
        let path = workspace.path.clone();
        let inspected = async {
            let executions = self
                .cleanup_executions(daemon, &workspace.id, cancelled)
                .await?;
            if usage_reason(&executions).is_some() {
                return Ok(None);
            }
            let mut check =
                (self.inspect_removal(daemon, workspace, InspectionPolicy::GitOnly, executions))
                    .await?;
            if !off_runtime::is_dir(&path).await?
                || !Rule::Merged.allows(&check)
                || git::status::operation_in_progress(&path).await?
                || ((agent_blocked || check.dirty) && !has_own_commits(&check.workspace).await?)
                || (check.dirty
                    && !self
                        .checkpoint_keeps_unsaved_files(
                            daemon,
                            &check.workspace,
                            CheckpointCause::Removal,
                        )
                        .await?)
            {
                return Ok(None);
            }
            check.load_directory_processes(users).await?;
            if !Rule::Merged.allows(&check) {
                return Ok(None);
            }
            Ok(Some(head(&path).await?))
        };
        self.file_access
            .checked(&self.notifications, &path, inspected)
            .await
    }

    /// Inspected under `FileAccess::checked`. `None` when its commands,
    /// leases or a process `users` finds in it keep it.
    pub async fn idle_timer_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        worktree: &Worktree,
        users: &process::DirectoryUsers,
    ) -> Result<Option<String>> {
        let path = &worktree.path;
        let inspected = async {
            let executions = self.cleanup_executions(daemon, id, &[]).await?;
            if usage_reason(&executions).is_some()
                || !off_runtime::is_dir(path).await?
                || directory_in_use(path, &executions, users).await?
            {
                return Ok(None);
            }
            Ok(Some(head(path).await?))
        };
        self.file_access
            .checked(&self.notifications, path, inspected)
            .await
    }

    pub async fn walk_worktree(&self, worktree: &Worktree) -> Result<Tree> {
        let path = worktree.path.clone();
        tokio::task::spawn_blocking(move || crate::cleanup::walk(&path)).await?
    }
}

/// Running commands keep the worktree. Saved stopped work and idle restores
/// do not imply use, and the space's state holds its leases.
fn usage_reason(executions: &CleanupExecutions) -> Option<CleanupReason> {
    (executions.running > 0).then_some(CleanupReason::RunningCommands)
}
