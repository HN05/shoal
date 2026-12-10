//! The containers of the runner's CI jobs, which the leases' runtime runs
//! and the daemon's state directory marks as its own.
use std::collections::HashSet;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::ContainerOwner;
use shoal_ids::space_ids::SpaceId;
use shoal_runner::daemon::JobContainers;

use crate::daemon::Manager;

impl JobContainers for Manager {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(self.leases.job_container_host())
    }

    fn remove_job_containers<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let owner = ContainerOwner::of_state(&self.paths.state);
            self.leases.remove_job_containers(&owner, space).await
        })
    }

    fn sweep_job_containers<'a>(&'a self, live: &'a HashSet<SpaceId>) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let owner = ContainerOwner::of_state(&self.paths.state);
            self.leases.sweep_job_containers(&owner, live).await
        })
    }
}
