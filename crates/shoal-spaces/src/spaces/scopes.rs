use crate::Spaces;
use crate::scope::tokens;
use anyhow::{Result, ensure};
use shoal_protocol::{scope_tokens::ScopeToken, space_names::SpaceSelector};

impl Spaces {
    pub async fn issue_scope(&self, selector: &SpaceSelector) -> Result<ScopeToken> {
        let id = self.select_space_id(selector).await?;
        self.store.write(move |tx| tokens::issue(tx, &id)).await
    }

    pub async fn revoke_scope(&self, selector: &SpaceSelector, token: ScopeToken) -> Result<()> {
        let id = self.select_space_id(selector).await?;
        let revoked = (self.store)
            .write(move |tx| tokens::revoke(tx, &id, &token))
            .await?;
        ensure!(revoked, "space {selector} issued no such scope token");
        Ok(())
    }
}
