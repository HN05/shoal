use anyhow::Result;
use shoal_daemon_base::claims::Claim;
use shoal_protocol::space_names::SpaceSelector;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{Space, Workspace};

impl Spaces {
    pub async fn claim_workspace_items(
        &self,
        selector: &SpaceSelector,
    ) -> Result<(Workspace, Claim)> {
        let id = self.workspace(selector).await?.id;
        let guard = self.claims.space_items([&id]).await?;
        Ok((self.workspace_by_id(&id).await?, guard))
    }

    pub async fn claim_space_items(&self, selector: &SpaceSelector) -> Result<(Space, Claim)> {
        let id = self.select_space_id(selector).await?;
        let guard = self.claims.space_items([&id]).await?;
        Ok((self.space(&SpaceSelector::id(&id)).await?, guard))
    }

    /// A workspace whose worktree does not exist yet reads its forge in the
    /// checkout.
    pub async fn verify_space(&self, daemon: &dyn Daemon, space: &Space) -> Result<()> {
        match space.to_workspace() {
            Some(workspace) if !workspace.checkout.unborn() => {
                self.verify_worktree(daemon, &workspace).await
            }
            _ => Ok(()),
        }
    }
}
