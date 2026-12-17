//! The container image a repository's seed builds in on this machine, as
//! `docs/design/repositories.md` describes under Seeds in an image.
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use shoal_core::config::Effective;
use shoal_daemon_base::{
    containers::{JobRuntime, RuntimeAnswer, WorkspaceContainerJobs},
    log,
};
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    Repositories,
    daemon::{Containers, Daemon},
};

/// How long a seed's build reads its image as the runtime has it before it
/// pulls the image again, which finds a tag pushed again.
const PULL_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The image a seed builds in, as this machine's runtime has it.
#[derive(Debug, Clone)]
pub(crate) struct SeedImage {
    pub(crate) runtime: JobRuntime,
    pub(crate) name: String,
    /// The image's ID, which names its content whatever tag names it.
    pub(crate) id: String,
}

/// Whether reading an image may pull it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fetch {
    /// Read it as the runtime has it, as a new workspace does.
    Local,
    /// Pull it when the runtime lacks it or its last pull is due, as a
    /// refresh of the seed does.
    Refresh,
}

pub(super) fn pull_due(pulled: Option<Instant>, now: Instant) -> bool {
    pulled.is_none_or(|pulled| now.duration_since(pulled) >= PULL_INTERVAL)
}

/// Where a repository's seed builds on this machine.
#[derive(Debug)]
pub(super) enum SeedPlace {
    Host,
    Image(SeedImage),
    /// In an image whose ID is unknown now: the runtime or the runner did
    /// not answer, or the runtime lacks the image while it is read as it is.
    Unavailable,
}

impl Repositories {
    /// Where the seed of `repository`, under `settings`, builds on this
    /// machine: in the configured image where the machine's runner runs the
    /// repository's `[shoal, docker]` jobs, with its ID as the runtime has
    /// it after `fetch`, else on the host.
    pub(super) async fn seed_image(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        settings: &Effective,
        fetch: Fetch,
    ) -> Result<SeedPlace> {
        let Some(name) = settings.setup.seed.image.as_deref() else {
            return Ok(SeedPlace::Host);
        };
        if !settings.setup.builds_seed() {
            return Ok(SeedPlace::Host);
        }
        let runtime = match image_runtime(daemon, repository).await {
            Ok(runtime) => runtime,
            Err(place) => return Ok(place),
        };
        let containers = daemon.containers();
        let local = containers.image_id(&runtime, name).await?;
        let id = if fetch == Fetch::Refresh && (local.is_none() || self.seeds.pull_due(repository))
        {
            let pulled = pulled_id(containers, &runtime, name, local).await;
            self.seeds.record_pull(repository);
            pulled?
        } else {
            local
        };
        Ok(match id {
            Some(id) => SeedPlace::Image(SeedImage {
                runtime,
                name: name.to_owned(),
                id,
            }),
            None => SeedPlace::Unavailable,
        })
    }
}

/// The runtime a seed of `repository` builds in on this machine, or where
/// the seed builds without it.
async fn image_runtime(
    daemon: &dyn Daemon,
    repository: &RepositoryId,
) -> Result<JobRuntime, SeedPlace> {
    let jobs = daemon
        .job_workspaces()
        .runs_workspace_containers(repository);
    match jobs.await {
        WorkspaceContainerJobs::Runs => {}
        WorkspaceContainerJobs::RunsNone => return Err(SeedPlace::Host),
        WorkspaceContainerJobs::Unanswered => return Err(SeedPlace::Unavailable),
    }
    match daemon.containers().job_runtime().await {
        RuntimeAnswer::Serves(runtime) => Ok(runtime),
        RuntimeAnswer::Absent => Err(SeedPlace::Host),
        RuntimeAnswer::Unanswered => Err(SeedPlace::Unavailable),
    }
}

/// The ID of `name` once `containers` pulled it through `runtime`, or
/// `local`, the ID the runtime had, where the pull fails: a registry out of
/// reach, or an image built only on this machine, leaves the seed building in
/// the image the runtime has.
async fn pulled_id(
    containers: &dyn Containers,
    runtime: &JobRuntime,
    name: &str,
    local: Option<String>,
) -> Result<Option<String>> {
    match containers.pull_image(runtime, name).await {
        Ok(()) => {
            let id = containers.image_id(runtime, name).await?;
            let id = id.with_context(|| format!("the runtime pulled {name}, and lacks it"))?;
            Ok(Some(id))
        }
        Err(error) if local.is_some() => {
            log!("seed image {name}: {error:#}; the seed builds in the image the runtime has");
            Ok(local)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
