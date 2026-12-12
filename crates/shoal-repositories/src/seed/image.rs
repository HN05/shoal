//! The container image a repository's seed builds in on this machine, as
//! `docs/design/repositories.md` describes under Seeds in an image.
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use shoal_core::config::Effective;
use shoal_daemon_base::containers::{JobRuntime, workspace_containers};
use shoal_ids::repository_ids::RepositoryId;

use crate::{Repositories, daemon::Daemon};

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

/// The image `image` that a seed builds in on a machine of `os` whose
/// container runtime is `runtime`, with that runtime: one the repository
/// configures, where the machine runs its `[shoal, docker]` jobs. Elsewhere
/// the seed builds on the host, which serves the machine's own workspaces.
pub(super) fn image_runtime<'a>(
    image: Option<&'a str>,
    runner_enabled: bool,
    os: &str,
    runtime: Option<JobRuntime>,
) -> Option<(&'a str, JobRuntime)> {
    let image = image.filter(|_| runner_enabled)?;
    workspace_containers(os, runtime.as_ref()).ok()?;
    Some((image, runtime?))
}

/// Whether a pull that last ran at `pulled` is due at `now`.
pub(super) fn pull_due(pulled: Option<Instant>, now: Instant) -> bool {
    pulled.is_none_or(|pulled| now.duration_since(pulled) >= PULL_INTERVAL)
}

impl Repositories {
    /// The image the seed of `repository`, under `settings`, builds in on
    /// this machine, if it builds in one, with its ID as the runtime has it
    /// after `fetch`. `None` for one the runtime lacks while `fetch` reads
    /// it as it is.
    pub(super) async fn seed_image(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        settings: &Effective,
        fetch: Fetch,
    ) -> Result<Option<SeedImage>> {
        let configured = settings.setup.seed.image.as_deref();
        if configured.is_none() {
            return Ok(None);
        }
        let runtime = daemon.containers().job_runtime().await;
        let enabled = settings.runner.enabled;
        let Some((name, runtime)) =
            image_runtime(configured, enabled, std::env::consts::OS, runtime)
        else {
            return Ok(None);
        };
        let containers = daemon.containers();
        let mut id = containers.image_id(&runtime, name).await?;
        if fetch == Fetch::Refresh && (id.is_none() || self.seeds.pull_due(repository)) {
            containers.pull_image(&runtime, name).await?;
            self.seeds.record_pull(repository);
            id = containers.image_id(&runtime, name).await?;
            id = Some(id.with_context(|| format!("the runtime pulled {name}, and lacks it"))?);
        }
        Ok(id.map(|id| SeedImage {
            runtime,
            name: name.to_owned(),
            id,
        }))
    }
}

#[cfg(test)]
mod tests;
