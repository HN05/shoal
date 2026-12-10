use anyhow::{Context, Result};

use crate::{
    capability::CapabilityRequests,
    repo::{Repositories, RepositoryShapes},
    transport::account::Account,
};
use shoal_forge_types::{ForgeRepo, capability::Capability, repo::remote_url::RemoteUrl};

#[shoal_forge_derive::extension(pub ForkRequests)]
impl ForgeRepo {
    pub async fn pushable(&self, account: &Account) -> Result<bool> {
        self.kind().pushable(self, account).await
    }

    pub async fn fork(&self, account: &Account) -> Result<ForgeRepo> {
        self.require(Capability::Forks)?;
        let path = self.kind().fork(self, account).await?;
        Ok(self.sibling(&path))
    }

    pub fn remote_like(&self, remote: &str) -> Result<String> {
        RemoteUrl::parse(remote)
            .and_then(|url| url.with_path(&self.path))
            .with_context(|| format!("{remote} names no repository path"))
    }
}

#[cfg(test)]
mod tests;
