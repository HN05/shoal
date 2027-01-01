use anyhow::Result;
use shoal_protocol::{
    model::Repository,
    repository::{OriginKey, Selector},
};

use super::Manager;

impl Manager {
    pub(super) async fn share_repository(
        &self,
        selector: impl Into<Selector>,
        shared: bool,
    ) -> Result<Repository> {
        let selector = selector.into();
        let before = self.repositories.repository(selector.clone()).await?;
        let repository = self.repositories.share(selector, shared).await?;
        if before.shared_url.is_none() {
            self.take_shared_repository_config(&repository).await;
        }
        self.hub.shared_repositories_changed();
        self.hub.shared_repository_configs_changed();
        Ok(repository)
    }

    async fn take_shared_repository_config(&self, repository: &Repository) {
        let Some(url) = &repository.shared_url else {
            return;
        };
        let origin = OriginKey::of(url);
        (self.hub)
            .shared_registration_joined(self, &repository.id, &origin)
            .await;
    }
}
