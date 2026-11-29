//! The fixture's one registered repository.
use std::sync::atomic::Ordering;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{model::Repository, protocol::ItemContext};

use super::Recorded;
use crate::daemon::Repositories;

impl Repositories for Recorded {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        let mut repository = self.repository.clone();
        repository.contribution = self.contribution.load(Ordering::Relaxed);
        Box::pin(async move { Ok(vec![repository]) })
    }

    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(async move {
            let repositories = self.repositories().await?;
            (repositories.into_iter())
                .find(|repository| repository.id == *id)
                .ok_or_else(|| anyhow::anyhow!("no repository {id}"))
        })
    }

    /// The repository is named by its ID.
    fn named_repository<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(async move {
            let id = RepositoryId::from(name);
            self.repository(&id).await
        })
    }

    /// Every request made with a context acts in the repository.
    fn context_repository(
        &self,
        context: Option<ItemContext>,
    ) -> BoxFuture<'_, Result<Option<RepositoryId>>> {
        let repository = context.map(|_| self.repository.id.clone());
        Box::pin(async move { Ok(repository) })
    }

    fn ensure_repository_available<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<()>> {
        let removing = self.removing.load(Ordering::Relaxed);
        Box::pin(async move {
            anyhow::ensure!(!removing, "repository {id} is being removed");
            Ok(())
        })
    }
}
