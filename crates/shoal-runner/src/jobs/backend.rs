//! Which backend runs a claimed job's steps: containers for a job that asks
//! for them, the host for every other.
use anyhow::{Context, Result};
use shoal_core::config::repo::CONTAINER_LABEL;
use shoal_daemon_base::containers::JobRuntime;
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::ForgeRepo;

use crate::{Runner, daemon::Daemon};

/// Where a claimed job's steps run.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Host,
    /// In containers of `runtime`.
    Container(JobRuntime),
}

/// The backend of a job that runs on `labels`, on a machine whose container
/// runtime is `runtime`, if any.
pub(super) fn job_backend(labels: &[String], runtime: Option<JobRuntime>) -> Result<Backend> {
    if !labels.iter().any(|label| label == CONTAINER_LABEL) {
        return Ok(Backend::Host);
    }
    let runtime = runtime.context(
        "the job runs in containers, and no container runtime serves its API on this machine",
    )?;
    Ok(Backend::Container(runtime))
}

impl Runner {
    /// The runtime that runs `forge`'s container jobs here, none where its
    /// runner runs none or no runtime serves its API.
    pub(super) async fn job_runtime(
        &self,
        daemon: &dyn Daemon,
        forge: &ForgeRepo,
    ) -> Option<JobRuntime> {
        if !forge.runs_container_jobs() {
            return None;
        }
        daemon.job_containers().job_runtime().await
    }
}

#[cfg(test)]
mod tests;
