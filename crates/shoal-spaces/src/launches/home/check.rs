use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::Launch;

use super::{Reading, Settled, Settling};
use crate::{launches::shape::Shape, model::Workspace, scope::Caller};

impl Spaces {
    pub(in crate::launches) async fn check_home(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let settling = self
            .settle_home(daemon, launch, shape, Reading::Check, caller)
            .await?;
        let repository = match &settling {
            Settling::New(settled) => settled.repo.as_ref().map(|repo| &repo.id),
            Settling::Existing(workspace) => Some(workspace.repository_id()),
        };
        self.check_named_blockers(daemon, launch, repository, caller)
            .await?;
        let workspace = self
            .check_settling(daemon, launch, settling, caller)
            .await?;
        if let Some(workspace) = &workspace {
            self.check_takes_worker(daemon, launch, workspace).await?;
        }
        Ok(workspace)
    }

    async fn check_settling(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        settling: Settling,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let settled = match settling {
            Settling::New(settled) => *settled,
            Settling::Existing(workspace) => return Ok(Some(*workspace)),
        };
        let Settled { repo, creation, .. } = settled;
        match (repo, creation) {
            (Some(repo), Some(creation)) if !creation.at_commit => {
                let reopened = self.reopened_workspace(daemon, &repo, &creation).await?;
                (self.check_new_worktree(daemon, launch, (repo, creation), caller)).await?;
                Ok(reopened)
            }
            (repo, _) => {
                if let Some(worktree) = &launch.write {
                    (self.check_writes(daemon, caller, worktree)).await?;
                }
                let repository = repo.as_ref().map(|repo| &repo.id);
                (self.check_launch_parent(daemon, launch, repository, caller)).await?;
                Ok(None)
            }
        }
    }
}
