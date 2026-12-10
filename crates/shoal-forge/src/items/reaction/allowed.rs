use anyhow::Result;

use crate::{
    capability::CapabilityRequests, items::reaction::Reactions, transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo, capability::Capability, items::reaction::allowed::AllowedReactions,
};

#[shoal_forge_derive::extension(pub AllowedReactionRequests)]
impl ForgeRepo {
    pub async fn allowed_reactions(&self, account: &Account) -> Result<AllowedReactions> {
        self.require(Capability::Reactions)?;
        self.kind().allowed_reactions(self, account).await
    }
}

#[cfg(test)]
mod tests;
