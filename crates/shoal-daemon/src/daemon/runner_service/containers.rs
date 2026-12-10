//! The container runtime of the runner's CI jobs, which the leases find.
use futures_util::future::BoxFuture;
use shoal_runner::daemon::JobContainers;

use crate::daemon::Manager;

impl JobContainers for Manager {
    fn container_host(&self) -> BoxFuture<'_, Option<String>> {
        Box::pin(self.leases.job_container_host())
    }
}
