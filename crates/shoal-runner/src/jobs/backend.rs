use anyhow::{Context, Result};
use shoal_core::config::{Runner as RunnerSettings, repo::CONTAINER_LABEL};
use shoal_daemon_base::containers::{
    JobRuntime, RuntimeAnswer, WorkspaceContainerJobs, workspace_containers,
    workspace_containers_on,
};
use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::ForgeRepo;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{RunnerLabels, WORKSPACE_LABEL, in_workspace_containers};

use crate::{Runner, daemon::Daemon};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Backend {
    Host,
    Container { docker_host: String, reach: Reach },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// The job's containers reach nothing of the host, as on any other Docker
    /// runner.
    Nothing,
    /// The job's workspace, its repository's caches and its `TMPDIR`.
    Workspace,
}

impl Backend {
    /// Containers that reach nothing of the host check out their own code.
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

/// A job asks for a workspace's containers with `[shoal, docker]`. A runner
/// whose `runner.enabled` is off takes none, whatever registration the forge
/// still keeps.
fn takes_workspace_container_jobs(
    forge: &ForgeRepo,
    settings: &RunnerSettings,
    labels: &RunnerLabels,
) -> bool {
    let job = [WORKSPACE_LABEL, CONTAINER_LABEL].map(str::to_owned);
    settings.enabled && super::reports::takes_as_matched(forge, labels, &job)
}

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
    /// A lookup that fails leaves it unanswered.
    pub async fn runs_workspace_containers(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
    ) -> WorkspaceContainerJobs {
        let registration = match self.runner_registration(repository).await {
            Ok(Some(registration)) => registration,
            Ok(None) => return WorkspaceContainerJobs::RunsNone,
            Err(_) => return WorkspaceContainerJobs::Unanswered,
        };
        let Ok(forge) = self.forges.forge(&registration.forge_repository).await else {
            return WorkspaceContainerJobs::Unanswered;
        };
        let config = self.config();
        let settings = daemon
            .settings()
            .repository_settings_from(&config, repository);
        let Ok(settings) = settings.await else {
            return WorkspaceContainerJobs::Unanswered;
        };
        // Answered before the runtime, which may not answer.
        if !settings.runner.enabled || workspace_containers_on(std::env::consts::OS).is_err() {
            return WorkspaceContainerJobs::RunsNone;
        }
        let runtime = match self.job_runtime_answer(daemon, &forge).await {
            RuntimeAnswer::Serves(runtime) => Some(runtime),
            RuntimeAnswer::Absent => None,
            RuntimeAnswer::Unanswered => return WorkspaceContainerJobs::Unanswered,
        };
        let labels = super::host_labels(&settings.runner.labels, runtime.as_ref());
        match takes_workspace_container_jobs(&forge, &settings.runner, &labels) {
            true => WorkspaceContainerJobs::Runs,
            false => WorkspaceContainerJobs::RunsNone,
        }
    }

    async fn job_runtime_answer(&self, daemon: &dyn Daemon, forge: &ForgeRepo) -> RuntimeAnswer {
        if !forge.runs_container_jobs() {
            return RuntimeAnswer::Absent;
        }
        daemon.job_containers().job_runtime_answer().await
    }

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
