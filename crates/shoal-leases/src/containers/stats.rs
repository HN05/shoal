//! What each space's running containers use, as the runtime reads them:
//! the containers Compose labelled with the project name Shoal gave a
//! workspace's project, so no Compose file is read, and those Shoal
//! labelled with a CI job's space.
use shoal_daemon_base::containers::{ContainerOwner, ContainerUsage};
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
mod sample;

impl Leases {
    /// What the containers of each workspace whose project may run use, or
    /// why its runtime could not say, within `limit`, which stops the
    /// runtime calls still running.
    pub async fn container_usage(
        &self,
        limit: Duration,
        owner: &ContainerOwner,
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
                usage.extend(read_runtime(runtime, projects, environment).await);
            }
            usage
        };
        // Each read samples for a second, so they run at once.
        let read = async {
            let (mut usage, jobs) = tokio::join!(projects, read_jobs(environment, owner));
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

/// What the running containers of each CI job `owner` ran use, by the job's
/// space, on each runtime that serves its API here, whichever runtime the
/// machine runs jobs on now. Fails when a runtime cannot list them, since
/// no job's usage would then be complete.
async fn read_jobs(
    environment: &Environment,
    owner: &ContainerOwner,
) -> Result<Vec<(SpaceId, Result<ContainerUsage>)>> {
    let mut usage = Vec::new();
    for runtime in ContainerRuntime::ALL {
        let Some(engine) = Engine::reachable(runtime, environment).await else {
            continue;
        };
        let groups = (jobs::running_job_containers(&engine, owner).await)
            .context("list the containers of CI jobs")?;
        usage.extend(api::grouped_usage(&engine, groups).await);
    }
    Ok(usage)
}

/// What the running containers of each of `projects` on `runtime` use: as
/// its API reads them where it serves one this machine reaches, else as its
/// commands do.
async fn read_runtime(
    runtime: ContainerRuntime,
    projects: Vec<ContainerProject>,
    environment: &Environment,
) -> Vec<(SpaceId, Result<ContainerUsage>)> {
    if projects.is_empty() {
        return Vec::new();
    }
    match Engine::reachable(runtime, environment).await {
        Some(engine) => api::read(&engine, &projects).await,
        None => commands::read(runtime, projects).await,
    }
}
