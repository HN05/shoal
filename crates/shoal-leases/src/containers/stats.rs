//! Containers are found by the project name Compose labelled them with, so
//! no Compose file is read, and by the CI job's space Shoal labelled them
//! with.
use shoal_core::host_readings::HostReadings;
use shoal_daemon_base::containers::{ContainerOwner, ContainerUsage, JobContainerHosts};
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;

use super::{engine::Engine, jobs, records};
use crate::{Leases, env::Environment};
use shoal_protocol::containers::{ContainerProject, ContainerRuntime};

/// The label Compose gives each container of a project, holding its name.
const PROJECT_LABEL: &str = "com.docker.compose.project";

mod api;
mod commands;

pub(in crate::containers) use api::tree_usage;
mod sample;
mod swap;

impl Leases {
    /// `limit` stops the runtime calls still running.
    pub async fn container_usage(
        &self,
        limit: Duration,
        owner: &ContainerOwner,
        job_hosts: &JobContainerHosts,
    ) -> Result<Vec<(SpaceId, Result<ContainerUsage>)>> {
        let recorded = records::list(&self.store.state(), None);
        let active: Vec<ContainerProject> = (recorded.into_iter())
            .filter(|recorded| recorded.project.state.active())
            .map(|recorded| recorded.project)
            .collect();
        let environment = self.config.inherited();
        let projects = async {
            let mut usage = Vec::new();
            for runtime in ContainerRuntime::ALL {
                let projects = active.iter().filter(|project| project.runtime == runtime);
                let projects = projects.cloned().collect();
                usage.extend(read_runtime(runtime, projects, environment, &self.host).await);
            }
            usage
        };
        // Each read samples for a second, so they run at once.
        let read = async {
            let (mut usage, jobs) = tokio::join!(projects, read_jobs(job_hosts, owner));
            usage.extend(jobs?);
            Ok(usage)
        };
        (tokio::time::timeout(limit, read).await).with_context(|| {
            format!(
                "the container runtime did not answer within {} seconds",
                limit.as_secs()
            )
        })?
    }
}

/// Fails when a running job's API does not answer, or an API cannot list
/// its containers, since their usage would then be missing. An API that
/// only ended jobs name and that does not answer is left out: nothing reads
/// what it runs.
async fn read_jobs(
    job_hosts: &JobContainerHosts,
    owner: &ContainerOwner,
) -> Result<Vec<(SpaceId, Result<ContainerUsage>)>> {
    let mut usage = Vec::new();
    let running = job_hosts.running.iter().map(|host| (host, true));
    let ended = job_hosts.ended.iter().map(|host| (host, false));
    for (docker_host, required) in running.chain(ended) {
        let engine = match Engine::at(docker_host).await {
            Ok(engine) => engine,
            Err(_) if !required => continue,
            Err(error) => return Err(error),
        };
        let groups = (jobs::running_job_containers(&engine, owner).await)
            .context("list the containers of CI jobs")?;
        usage.extend(api::grouped_usage(&engine, groups).await);
    }
    Ok(usage)
}

async fn read_runtime(
    runtime: ContainerRuntime,
    projects: Vec<ContainerProject>,
    environment: &Environment,
    host: &HostReadings,
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    if projects.is_empty() {
        return Vec::new();
    }
    match Engine::reachable(runtime, environment, host).await {
        Some(engine) => api::read(&engine, &projects).await,
        None => commands::read(runtime, projects).await,
    }
}
