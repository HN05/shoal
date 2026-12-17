use std::path::Path;

use anyhow::Result;
use shoal_forge::transport::account::Account;
use shoal_forge_types::ForgeRepo;
use shoal_protocol::model::{Repository, Workspace};

use crate::{Links, place::Place};

impl Links {
    pub fn place_account(&self, place: &Place) -> Account {
        match place {
            Place::Checkout(_) => self.forges.user_account(),
            Place::Space(_) => self.forges.agent_account(),
        }
    }

    pub fn user_account(&self) -> Account {
        self.forges.user_account()
    }

    pub async fn workspace_forge_account(
        &self,
        workspace: &Workspace,
    ) -> Result<(ForgeRepo, Account)> {
        self.origin_forge_account(&workspace.path).await
    }

    pub async fn origin_forge_account(&self, path: &Path) -> Result<(ForgeRepo, Account)> {
        let forge = self.forges.origin_forge(path).await?;
        Ok((forge, self.forges.agent_account()))
    }

    pub async fn checkout_forge_account(
        &self,
        repository: &Repository,
    ) -> Result<(ForgeRepo, Account)> {
        let forge = self.forges.checkout_forge(repository).await?;
        Ok((forge, self.forges.agent_account()))
    }
}
