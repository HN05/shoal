//! The container runtime the leases reach, which runs seed builds in an
//! image, and the runner's job workspaces that run their steps in one.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::containers::{JobRuntime, RuntimeAnswer, WorkspaceContainerJobs};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_repositories::daemon::{Containers, JobWorkspaces};

use crate::daemon::Manager;

impl Containers for Manager {
    fn job_runtime(&self) -> BoxFuture<'_, RuntimeAnswer> {
        Box::pin(self.leases.job_runtime_answer())
    }

    fn image_id<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(self.leases.image_id(runtime, image))
    }

    fn pull_image<'a>(
        &'a self,
        runtime: &'a JobRuntime,
        image: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.leases.pull_image(runtime, image))
    }

    fn container_usage<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Option<TreeUsage>>> {
        Box::pin(self.leases.container_tree_usage(docker_host, name))
    }

    fn container_oom_killed<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.leases.container_oom_killed(docker_host, name))
    }

    fn remove_container<'a>(
        &'a self,
        docker_host: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.leases.remove_container(docker_host, name))
    }
}

impl JobWorkspaces for Manager {
    fn runs_workspace_containers<'a>(
        &'a self,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, WorkspaceContainerJobs> {
        Box::pin(self.runner.runs_workspace_containers(self, repository))
    }

    fn job_in_workspace_containers(&self, id: &SpaceId) -> bool {
        self.runner.job_in_workspace_containers(id)
    }
}
