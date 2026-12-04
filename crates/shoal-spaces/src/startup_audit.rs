//! The startup audit of workspace ownership, and the cleanup sweep's
//! recheck of the workspaces it failed, through which a worktree on a
//! volume that mounted late, or whose file access stalled, recovers.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_store::transitions::Transition;

use crate::{
    model::Workspace,
    state::WorkspaceState,
    {log, workspace::VerifiedWorktree},
};

/// How the startup audit's workspace errors begin, which the recheck looks
/// for.
pub const STARTUP_OWNERSHIP_FAILURE: &str = "startup ownership check failed";

impl Spaces {
    /// Never deletes work, releases leases, or assumes unknown executions are
    /// dead. Invalid ready workspaces are quarantined as failed.
    pub async fn audit_worktrees(&self, daemon: &dyn Daemon) -> Result<()> {
        for workspace in self.list_workspaces().await? {
            if workspace.state != WorkspaceState::Ready {
                continue;
            }
            let verified = self.verify_and_record_worktree(daemon, &workspace, true);
            match self
                .file_access
                .checked(&self.notifications, &workspace.path, verified)
                .await
            {
                Err(error) => {
                    let error = format!("{STARTUP_OWNERSHIP_FAILURE}: {error:#}");
                    self.quarantine_unowned(&workspace, error).await?;
                }
                Ok(VerifiedWorktree {
                    identity: Err(error),
                }) => log!(
                    "worktree identity not recorded for {}: {error:#}",
                    workspace.name
                ),
                Ok(_) => {}
            }
        }
        Ok(())
    }

    /// Fail the ready `workspace` whose worktree did not verify as its own.
    async fn quarantine_unowned(&self, workspace: &Workspace, error: String) -> Result<()> {
        let (ready, failed) = ([WorkspaceState::Ready], WorkspaceState::Failed);
        match (self.move_state(&workspace.id, &ready, failed, Some(error))).await? {
            // One that an operation took since it was listed, or that went,
            // is that operation's to settle.
            Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
        }
    }

    /// Makes ready again each workspace the startup audit failed once its
    /// worktree verifies. Other failures, such as a failed setup, stay for
    /// the user. A repository whose Git gate is busy waits for the next
    /// pass.
    pub async fn recheck_startup_failures(&self, daemon: &dyn Daemon) -> Result<()> {
        for workspace in self.list_workspaces().await? {
            if !failed_at_startup(&workspace) {
                continue;
            }
            if let Err(error) = self.recheck_startup_failure(daemon, &workspace).await {
                log!("ownership recheck skipped {}: {error:#}", workspace.name);
            }
        }
        Ok(())
    }

    async fn recheck_startup_failure(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let Some(_git) = self.gates.try_lock_git(workspace.repository_id()) else {
            return Ok(());
        };
        // Check without reserving first, so a workspace that still fails
        // never leaves the failed state for another operation to trip over.
        let verified = self.verify_worktree(daemon, workspace);
        if self
            .file_access
            .checked(&self.notifications, &workspace.path, verified)
            .await
            .is_err()
        {
            return Ok(());
        }
        let reserved = self
            .reserve_lifecycle(&workspace.id, WorkspaceState::Reconciling)
            .await?;
        // Another operation may have changed the workspace since it was
        // listed.
        let current = self.workspace_by_id(&workspace.id).await?;
        let mut listed = current.clone();
        listed.state = reserved.previous();
        let verified = failed_at_startup(&listed)
            && self
                .file_access
                .checked(
                    &self.notifications,
                    &current.path,
                    self.verify_and_record_worktree(daemon, &current, true),
                )
                .await
                .is_ok();
        if verified {
            (self.finish_lifecycle(reserved, WorkspaceState::Ready, None)).await?;
            log!("ownership of {} verified again; ready", workspace.name);
        } else {
            (self.release_lifecycle(reserved, current.repository.worktree.error)).await?;
        }
        Ok(())
    }
}

/// True only while nothing changed the workspace since the audit failed it.
fn failed_at_startup(workspace: &Workspace) -> bool {
    workspace.state == WorkspaceState::Failed
        && workspace
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with(STARTUP_OWNERSHIP_FAILURE))
}

#[cfg(test)]
mod tests;
