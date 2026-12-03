//! What each workspace's running containers use, as the runtime reads
//! them: the containers Compose labelled with the project name Shoal gave
//! it, so no Compose file is read.
use shoal_daemon_base::containers::ContainerUsage;
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;

use super::{engine::Engine, records};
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
    ) -> Result<Vec<(SpaceId, Result<ContainerUsage>)>> {
        let recorded = self.store.read(|db| records::list(db, None)).await?;
        let active: Vec<ContainerProject> = (recorded.into_iter())
            .filter(|recorded| recorded.project.state.active())
            .map(|recorded| recorded.project)
            .collect();
        let environment = self.config.inherited();
        let read = async {
            let mut usage = Vec::new();
            for runtime in ContainerRuntime::ALL {
                let projects = active.iter().filter(|project| project.runtime == runtime);
                let projects = projects.cloned().collect();
                usage.extend(read_runtime(runtime, projects, environment).await);
            }
            usage
        };
        (tokio::time::timeout(limit, read).await).with_context(|| {
            format!(
                "the container runtime did not answer within {} seconds",
                limit.as_secs()
            )
        })
    }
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
