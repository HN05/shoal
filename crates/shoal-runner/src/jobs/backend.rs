//! Which backend runs a claimed job's steps: containers for a job that asks
//! for them, the host for every other.
use anyhow::{Context, Result};
use shoal_core::config::repo::CONTAINER_LABEL;
use shoal_daemon_base::containers::{JobRuntime, RuntimeMode};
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

/// Why this machine runs no job in a workspace's containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoWorkspaceContainers {
    NoRuntime,
    NotLinux,
    Rootful,
}

impl std::fmt::Display for NoWorkspaceContainers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoRuntime => "no container runtime serves its API on this machine",
            Self::NotLinux => "only Linux runs a workspace's steps in containers",
            Self::Rootful => {
                "the container runtime runs as root, so the files a job wrote in its workspace \
                 would be root's; run Docker or Podman rootless"
            }
        })
    }
}

impl std::error::Error for NoWorkspaceContainers {}

/// Whether a machine of `os` whose container runtime is `runtime` runs a
/// job in a workspace's containers. Only a rootless runtime makes the files
/// a container's root writes the user's, and Docker Desktop's bind mounts
/// through its VM make a large build tree slow.
pub fn workspace_containers(
    os: &str,
    runtime: Option<&JobRuntime>,
) -> Result<(), NoWorkspaceContainers> {
    let runtime = runtime.ok_or(NoWorkspaceContainers::NoRuntime)?;
    if os != "linux" {
        return Err(NoWorkspaceContainers::NotLinux);
    }
    match runtime.mode {
        RuntimeMode::Rootless => Ok(()),
        RuntimeMode::Rootful => Err(NoWorkspaceContainers::Rootful),
    }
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
