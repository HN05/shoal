//! Which backend runs a claimed job's steps: containers for a job that asks
//! for them, the host for every other.
use anyhow::{Context, Result};
use shoal_core::config::repo::CONTAINER_LABEL;
use shoal_daemon_base::containers::{JobRuntime, workspace_containers};
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::ForgeRepo;
use shoal_protocol::model::in_workspace_containers;

use crate::{Runner, daemon::Daemon};

/// Where a claimed job's steps run.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Host,
    /// In containers of the runtime whose API `docker_host` names.
    Container {
        docker_host: String,
        reach: Reach,
    },
}

/// What of the host a job's containers reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// Nothing: the job runs as on any other Docker runner.
    Nothing,
    /// The job's workspace, its repository's caches and its `TMPDIR`.
    Workspace,
}

impl Backend {
    /// Whether the job runs in a workspace from the seed: every job but one
    /// whose steps run in containers that reach nothing of the host, which
    /// check out their own code.
    pub(super) fn needs_worktree(&self) -> bool {
        !matches!(
            self,
            Self::Container {
                reach: Reach::Nothing,
                ..
            }
        )
    }
}

/// The backend of a job that runs on `labels`, on a machine of `os` whose
/// container runtime is `runtime`, if any.
pub(super) fn job_backend(
    labels: &[String],
    os: &str,
    runtime: Option<JobRuntime>,
) -> Result<Backend> {
    if !labels.iter().any(|label| label == CONTAINER_LABEL) {
        return Ok(Backend::Host);
    }
    let reach = if in_workspace_containers(labels) {
        workspace_containers(os, runtime.as_ref())
            .context("the job runs in a workspace's containers")?;
        Reach::Workspace
    } else {
        Reach::Nothing
    };
    let runtime = runtime.context(
        "the job runs in containers, and no container runtime serves its API on this machine",
    )?;
    Ok(Backend::Container {
        docker_host: runtime.docker_host,
        reach,
    })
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
