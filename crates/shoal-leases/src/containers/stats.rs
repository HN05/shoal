//! What each workspace's running containers use, as the runtime reads
//! them: the containers Compose labelled with the project name Shoal gave
//! it, so no Compose file is read.
use shoal_daemon_base::containers::ContainerUsage;
use std::time::Duration;

use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;

use super::records;
use crate::Leases;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime};

/// The label Compose gives each container of a project, holding its name.
const PROJECT_LABEL: &str = "com.docker.compose.project";

mod commands;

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
        let read = async {
            let mut usage = Vec::new();
            for runtime in ContainerRuntime::ALL {
                let projects = active.iter().filter(|project| project.runtime == runtime);
                usage.extend(commands::read(runtime, projects.cloned().collect()).await);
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
