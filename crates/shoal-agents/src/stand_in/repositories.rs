//! The repositories a test registers.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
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

    fn waits_for_seed_build(&self, space: &SpaceId) -> bool {
        self.awaiting_seed.lock().unwrap().contains(space)
    }

    /// Each worktree waits on unless its agent was asked to start at once, as the
    /// repositories decide it.
    fn recheck_seed_waits(&self) {
        let agents = self.service();
        let mut awaiting = self.awaiting_seed.lock().unwrap();
        awaiting.retain(|space| !agents.asked_at_once(space));
    }
}
