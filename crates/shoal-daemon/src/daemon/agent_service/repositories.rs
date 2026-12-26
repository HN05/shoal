//! The registered repositories, whose paths agents trust.
use crate::daemon::Manager;
use crate::model::Repository;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Repositories;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

impl Repositories for Manager {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(self.repositories.repository(id))
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(std::future::ready(Ok(self.repositories.list())))
    }

    fn waits_for_seed_build(&self, space: &SpaceId) -> bool {
        !self.repositories.prepares_for_seed_build(space).is_empty()
    }

    fn recheck_seed_waits(&self) {
        self.repositories.recheck_seed_waits();
    }
}
