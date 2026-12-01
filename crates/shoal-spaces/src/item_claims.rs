//! Taking a space's item claim, and verifying the worktree a request about
//! its items relies on.
use anyhow::Result;
use shoal_daemon_base::claims::Claim;
use shoal_protocol::space_names::SpaceSelector;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{Space, Workspace};

impl Spaces {
    /// Reads the workspace again once its item claim is held.
    pub async fn claim_workspace_items(
        &self,
        selector: &SpaceSelector,
    ) -> Result<(Workspace, Claim)> {
        let id = self.workspace(selector).await?.id;
        let guard = self.claims.space_items([&id]).await?;
        Ok((self.workspace_by_id(&id).await?, guard))
    }

    /// Reads the space again once its item claim is held.
    pub async fn claim_space_items(&self, selector: &SpaceSelector) -> Result<(Space, Claim)> {
        let id = self.space(selector).await?.id;
        let guard = self.claims.space_items([&id]).await?;
        Ok((self.space(&SpaceSelector::id(&id)).await?, guard))
    }

    /// A chat owns no worktree to verify, nor does a workspace whose worktree
    /// does not exist yet: it reads its forge in the checkout.
    pub async fn verify_space(&self, daemon: &dyn Daemon, space: &Space) -> Result<()> {
        match space.to_workspace() {
            Some(workspace) if !workspace.checkout.unborn() => {
                self.verify_worktree(daemon, &workspace).await
            }
            _ => Ok(()),
        }
    }
}
