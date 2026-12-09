//! The fixture's one registered repository.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use super::Recorded;
use crate::daemon::Repositories;
use crate::model::Repository;

impl Repositories for Recorded {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(async move {
            (*id == self.repository.id)
                .then(|| self.repository.clone())
                .with_context(|| format!("no repository {id}"))
        })
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(async { Ok(vec![self.repository.clone()]) })
    }
}
