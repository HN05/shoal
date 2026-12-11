//! Which backend runs a claimed job's steps: containers for a job that asks
//! for them, the host for every other.
use anyhow::{Context, Result};
use shoal_core::config::repo::CONTAINER_LABEL;
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::ForgeRepo;

use crate::{Runner, daemon::Daemon};

/// Where a claimed job's steps run.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Host,
    /// In containers of the runtime whose API `docker_host` names.
    Container {
        docker_host: String,
    },
}

/// The backend of a job that runs on `labels`, on a machine whose container
/// runtime serves its API at `host`, if any.
pub(super) fn job_backend(labels: &[String], host: Option<String>) -> Result<Backend> {
    if !labels.iter().any(|label| label == CONTAINER_LABEL) {
        return Ok(Backend::Host);
    }
    let docker_host = host.context(
        "the job runs in containers, and no container runtime serves its API on this machine",
    )?;
    Ok(Backend::Container { docker_host })
}

impl Runner {
    /// The `DOCKER_HOST` of the runtime that runs `forge`'s container jobs
    /// here, none where its runner runs none or no runtime serves its API.
    pub(super) async fn container_host(
        &self,
        daemon: &dyn Daemon,
        forge: &ForgeRepo,
    ) -> Option<String> {
        if !forge.runs_container_jobs() {
            return None;
        }
        daemon.job_containers().container_host().await
    }
}

#[cfg(test)]
mod tests;
