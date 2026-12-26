//! The registered repositories, whose paths agents trust.
use crate::daemon::{Manager, log};
use crate::model::{Repository, Space};
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::{daemon::Repositories, queue::cache_needs::CacheNeeds};
use shoal_core::config::repo::NeededCache;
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

    fn command_needs<'a>(
        &'a self,
        space: &'a Space,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, Result<CacheNeeds>> {
        Box::pin(async move {
            let demands = self.repositories.command_demands(self, space, caches);
            let (demands, revision) = demands.await?;
            Ok(CacheNeeds::Command { demands, revision })
        })
    }

    fn take_warmed<'a>(
        &'a self,
        space: &'a SpaceId,
        caches: &'a [NeededCache],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let among = std::slice::from_ref(space);
            let taking = async {
                let workspaces =
                    shoal_store::spaces::workspaces_among(&self.store.state(), Some(among))?;
                // A chat has no worktree to take them into.
                let Some(workspace) = workspaces.first() else {
                    return Ok(());
                };
                (self.repositories.take_warmed(self, workspace, caches)).await
            };
            if let Err(error) = taking.await {
                log!("a command in {space} starts without warmed outputs: {error:#}");
            }
        })
    }

    fn recheck_seed_waits(&self) {
        self.repositories.recheck_seed_waits();
    }
}
