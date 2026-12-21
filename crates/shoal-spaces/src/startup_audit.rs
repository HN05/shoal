use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_store::transitions::Transition;

use crate::{
    model::Workspace,
    state::WorkspaceState,
    {log, workspace::VerifiedWorktree},
};

pub const STARTUP_OWNERSHIP_FAILURE: &str = "startup ownership check failed";

impl Spaces {
    /// Never deletes work, releases leases, or assumes unknown executions are
    /// dead.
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

    async fn quarantine_unowned(&self, workspace: &Workspace, error: String) -> Result<()> {
        let (ready, failed) = ([WorkspaceState::Ready], WorkspaceState::Failed);
        match (self.move_state(&workspace.id, &ready, failed, Some(error))).await? {
            // A workspace that an operation took since it was listed, or that
            // went, is that operation's to settle.
            Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
        }
    }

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

fn failed_at_startup(workspace: &Workspace) -> bool {
    workspace.state == WorkspaceState::Failed
        && workspace
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with(STARTUP_OWNERSHIP_FAILURE))
}

#[cfg(test)]
mod tests;
