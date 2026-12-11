//! The containers of the runner's CI jobs, which the leases' runtimes run
//! and the daemon's state directory marks as its own.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::{ContainerOwner, JobContainerRemoval};
use shoal_ids::space_ids::SpaceId;
use shoal_runner::daemon::JobContainers;

use crate::daemon::Manager;

impl JobContainers for Manager {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(self.leases.job_container_host())
    }

    fn job_container_removal<'a>(
        &'a self,
        docker_host: &'a str,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<JobContainerRemoval>> {
        Box::pin(async move {
            let owner = self.container_owner();
            (self.leases)
                .job_container_removal(docker_host, &owner, space)
                .await
        })
    }

    fn job_container_spaces(&self) -> BoxFuture<'_, Result<Vec<(String, SpaceId)>>> {
        Box::pin(async move {
            let owner = self.container_owner();
            self.leases.job_container_spaces(&owner).await
        })
    }

    fn remove_job_containers<'a>(
        &'a self,
        docker_host: &'a str,
        removal: &'a JobContainerRemoval,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.leases.remove_job_containers(docker_host, removal))
    }
}

impl Manager {
    /// The owner of the containers of this daemon's CI jobs.
    pub(crate) fn container_owner(&self) -> ContainerOwner {
        ContainerOwner::of_state(&self.paths.state)
    }
}
