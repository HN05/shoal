//! The repositories a test registers.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use super::{NOT_HERE, Recorded};
use crate::daemon::Repositories;

impl Repositories for Recorded {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        let repositories = self.repositories.lock().unwrap();
        let found = repositories.iter().find(|repository| repository.id == *id);
        let found = found.cloned().context(NOT_HERE);
        Box::pin(async { found })
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        let repositories = self.repositories.lock().unwrap().clone();
        Box::pin(async { Ok(repositories) })
    }
}
