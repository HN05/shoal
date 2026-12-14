//! The container a seed build in an image runs each step in, as a
//! `[shoal, docker]` job's steps run: the seed worktree, the repository's
//! Git directory and its caches mounted at their host paths, so the outputs
//! and the paths they record are those a job's workspace sees.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use std::time::Duration;

use anyhow::{Result, bail};
use backon::ExponentialBuilder;
use shoal_core::process::usage::TreeUsage;
use shoal_daemon_base::log;
use shoal_ids::repository_ids::RepositoryId;

use super::image::SeedImage;
use crate::daemon::Containers;

/// The container a seed build's steps run in, one at a time under one name.
pub(super) struct StepContainer<'a> {
    image: &'a SeedImage,
    name: String,
    /// The directories of the host it mounts, each at its host path.
    mounts: Vec<PathBuf>,
    containers: &'a dyn Containers,
}

impl<'a> StepContainer<'a> {
    /// The container the steps of the seed of `repository` run in, in
    /// `image`, through `containers`. It mounts the seed `worktree`, the
    /// repository's Git directory and `caches`.
    pub(super) async fn prepare(
        image: &'a SeedImage,
        repository: &RepositoryId,
        worktree: &Path,
        caches: impl IntoIterator<Item = PathBuf>,
        containers: &'a dyn Containers,
    ) -> Result<Self> {
        let git = shoal_git::common_dir(worktree).await?;
        let mut mounts = vec![worktree.to_owned(), git];
        mounts.extend(caches);
        Ok(Self {
            image,
            name: container_name(repository),
            mounts,
            containers,
        })
    }

    /// `argv` as the runtime's CLI runs it in this container, in
    /// `worktree`, with the variables of `environment` taken from the CLI's
    /// own environment.
    pub(super) fn argv(
        &self,
        argv: &[OsString],
        worktree: &Path,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<Vec<OsString>> {
        run_argv(
            self.image,
            &self.name,
            (&self.mounts, worktree),
            environment.keys().map(String::as_str),
            argv,
        )
    }

    /// What the running step's container holds and has used, or nothing
    /// while it does not run or the runtime does not say.
    pub(super) async fn usage(&self) -> Option<TreeUsage> {
        let docker_host = &self.image.runtime.docker_host;
        let usage = self.containers.container_usage(docker_host, &self.name);
        usage.await.ok().flatten()
    }

    /// Whether the kernel's OOM killer killed a process of the step's
    /// container, which the container's state keeps until its removal. A
    /// state that cannot be read counts as no kill.
    pub(super) async fn oom_killed(&self) -> bool {
        let docker_host = &self.image.runtime.docker_host;
        let killed = self
            .containers
            .container_oom_killed(docker_host, &self.name);
        killed.await.unwrap_or(false)
    }

    /// Remove the step's container, which outlives the CLI that a stop or
    /// a deadline kills, once the runtime confirms it gone.
    pub(super) async fn remove(&self) {
        let docker_host = &self.image.runtime.docker_host;
        remove_until_gone(self.containers, docker_host, &self.name).await;
    }
}

/// Remove the container of a step of the seed of `repository` that a build
/// left running, as when the daemon's end cut it short. The name is the same
/// for every build of the repository, so nothing records it. Without a
/// runtime, no container is left.
pub(super) async fn remove_leftover(containers: &dyn Containers, repository: &RepositoryId) {
    let Some(runtime) = containers.job_runtime().await else {
        return;
    };
    let name = container_name(repository);
    remove_until_gone(containers, &runtime.docker_host, &name).await;
}

/// Remove the container `name` on the API at `docker_host`, trying again
/// until the runtime confirms it gone, so whoever waits for this, a build
/// holding its gate or a seed's removal, goes on only once nothing writes
/// to the worktree and the caches it mounts.
async fn remove_until_gone(containers: &dyn Containers, docker_host: &str, name: &str) {
    shoal_retry::until_ok(removal_delays(), || async {
        let removed = containers.remove_container(docker_host, name).await;
        if let Err(error) = &removed {
            log!("seed build container {name}: {error:#}; removing it again");
        }
        removed
    })
    .await
}

fn removal_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(60))
}

fn container_name(repository: &RepositoryId) -> String {
    format!("shoal-seed-{repository}")
}

/// `argv` as the CLI of `image`'s runtime runs it in a container of the
/// image named `name`, which stays once it exits so its state can be read
/// before its removal, mounting `mounts` each at its
/// host path, in `worktree`, with the variables `names` from the CLI's own
/// environment, so no value shows on its command line.
fn run_argv<'a>(
    image: &SeedImage,
    name: &str,
    (mounts, worktree): (&[PathBuf], &Path),
    names: impl Iterator<Item = &'a str>,
    argv: &[OsString],
) -> Result<Vec<OsString>> {
    let mut run: Vec<OsString> = (image.runtime.cli_argv().into_iter())
        .map(OsString::from)
        .collect();
    // An image's entrypoint would take the step's command as its arguments,
    // as `cargo` would `cargo build`; the step's command runs alone.
    run.extend(["run", "--pull=never", "--entrypoint=", "--name", name].map(OsString::from));
    for path in mounts {
        let path = mount_path(path)?;
        run.extend(["--volume".into(), format!("{path}:{path}").into()]);
    }
    run.extend(["--workdir".into(), worktree.into()]);
    for name in names.filter(|name| *name != shoal_core::env::PATH_PREFIX) {
        run.extend(["--env".into(), name.into()]);
    }
    run.push(image.id.clone().into());
    run.extend(argv.iter().cloned());
    Ok(run)
}

/// `path` as a `--volume` takes it, which separates its fields by colons.
fn mount_path(path: &Path) -> Result<&str> {
    match path.to_str() {
        Some(text) if !text.contains(':') => Ok(text),
        _ => bail!(
            "a seed build's container cannot mount {}, whose path is not UTF-8 or holds a colon",
            path.display()
        ),
    }
}

#[cfg(test)]
mod tests;
