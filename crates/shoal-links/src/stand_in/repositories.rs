//! The repositories the test records, and the syncs requested of them.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{Repository, Workspace};

use super::{NOT_RECORDED, StandIn};
use crate::daemon::Repositories;

impl Repositories for StandIn {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        let found = (self.repositories.iter()).find(|repository| repository.id == *id);
        let found = found.cloned().context(NOT_RECORDED);
        Box::pin(async { found })
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        let repositories = self.repositories.clone();
        Box::pin(async { Ok(repositories) })
    }

    fn repository_workspaces<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>> {
        Absent.repository_workspaces(id)
    }

    fn request_sync(&self, id: &RepositoryId) {
        let mut requests = self.sync_requests.lock().unwrap();
        requests.push(id.clone());
    }
}
