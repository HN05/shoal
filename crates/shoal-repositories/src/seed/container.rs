//! The container a seed build in an image runs each step in, as a
//! `[shoal, docker]` job's steps run: the seed worktree, the repository's
//! Git directory and its caches mounted at their host paths, so the outputs
//! and the paths they record are those a job's workspace sees.
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use backon::ExponentialBuilder;
use futures_util::future::BoxFuture;
use shoal_core::{
    env::git::gate::{NO_SYSTEM, SYSTEM},
    fsutil::atomic::{Permissions, ReplaceOptions, replace_atomically},
    process::usage::TreeUsage,
};
use shoal_daemon_base::{
    alerts::NewAlert,
    log,
    notifications::{About, AlertKind, Notifications},
};
use shoal_ids::repository_ids::RepositoryId;

use super::{
    Layout,
    image::SeedImage,
    state::{ContainerReading, Seeds},
};
use crate::daemon::Containers;

/// The container a seed build's steps run in, one at a time under one name.
pub(super) struct StepContainer<'a> {
    image: &'a SeedImage,
    name: String,
    /// What of the host it mounts, each at its host path.
    mounts: Vec<Mount>,
    containers: &'a dyn Containers,
    /// Where the build records that a step's container may run.
    marker: PathBuf,
    repository: RepositoryId,
    /// Where the daemon keeps what the container holds, which runs outside
    /// the work slice.
    seeds: &'a Seeds,
    alerts: &'a dyn RemovalAlerts,
    /// The system config file of the container's Git, which denies its
    /// pushes, since the push gate's helper on the host is out of its reach.
    git_system: PathBuf,
}

/// A path of the host that a step's container mounts at the same path.
struct Mount {
    path: PathBuf,
    read_only: bool,
}

impl Mount {
    fn writable(path: PathBuf) -> Self {
        Self {
            path,
            read_only: false,
        }
    }
}

/// Where distributions' Git reads its system config, which the denying
/// file includes in its place.
const IMAGE_SYSTEM_CONFIG: &str = "/etc/gitconfig";

impl<'a> StepContainer<'a> {
    /// The container the steps of the seed of `repository`, in `layout`,
    /// run in, in `image`, through `containers`, its readings kept in
    /// `seeds`. It mounts the seed worktree, the repository's Git directory,
    /// `caches` and, read-only, the Git config that denies its pushes.
    pub(super) async fn prepare(
        image: &'a SeedImage,
        (repository, layout): (&RepositoryId, &Layout),
        caches: impl IntoIterator<Item = PathBuf>,
        (containers, seeds, alerts): (&'a dyn Containers, &'a Seeds, &'a dyn RemovalAlerts),
    ) -> Result<Self> {
        let worktree = layout.worktree();
        let git = shoal_git::common_dir(&worktree).await?;
        let git_system = layout.container_git_config();
        let image_system = Path::new(IMAGE_SYSTEM_CONFIG);
        let denying = shoal_git::push_gate::denying_config(&worktree, image_system).await?;
        (fs::write(&git_system, denying))
            .with_context(|| format!("write {}", git_system.display()))?;
        let mut mounts: Vec<Mount> = ([worktree, git].into_iter().chain(caches))
            .map(Mount::writable)
            .collect();
        mounts.push(Mount {
            path: git_system.clone(),
            read_only: true,
        });
        Ok(Self {
            image,
            name: container_name(repository),
            mounts,
            containers,
            marker: layout.container_marker(),
            repository: repository.to_owned(),
            seeds,
            alerts,
            git_system,
        })
    }

    /// Record the runtime's API before a step starts the container, so a
    /// daemon's end before its removal leaves the next daemon where to
    /// remove it, even while no runtime answers discovery.
    pub(super) fn record_launch(&self) -> Result<()> {
        let docker_host = &self.image.runtime.docker_host;
        // Whole or not at all: a record cut short by a full disk would name
        // no API, and its removal would never succeed.
        let options = ReplaceOptions {
            permissions: Permissions::Temporary,
            sync: true,
        };
        (replace_atomically(&self.marker, docker_host.as_bytes(), options))
            .with_context(|| format!("write {}", self.marker.display()))?;
        // Unread until a read succeeds: the work's memory counts as unread
        // meanwhile, as a container that cannot be read makes it.
        (self.seeds).record_container(&self.repository, ContainerReading::Unread);
        Ok(())
    }

    /// `argv` as the runtime's CLI runs it in this container, in
    /// `worktree`, with the variables of `environment` and the one
    /// [`Self::deny_pushes`] sets taken from the CLI's own environment.
    pub(super) fn argv(
        &self,
        argv: &[OsString],
        worktree: &Path,
        environment: &BTreeMap<String, OsString>,
    ) -> Result<Vec<OsString>> {
        let git = [SYSTEM, NO_SYSTEM];
        let configured =
            (environment.keys().map(String::as_str)).filter(|name| !git.contains(name));
        run_argv(
            self.image,
            &self.name,
            (&self.mounts, worktree),
            configured.chain(git),
            argv,
        )
    }

    /// Point the container's Git, through the environment of `command`,
    /// the runtime's CLI, at the system config file that denies its pushes,
    /// whatever the image's environment sets.
    pub(super) fn deny_pushes(&self, command: &mut tokio::process::Command) {
        command.env(SYSTEM, &self.git_system).env(NO_SYSTEM, "0");
    }

    /// What the running step's container holds and has used, or nothing
    /// while it does not run or the runtime does not say.
    pub(super) async fn usage(&self) -> Option<TreeUsage> {
        let docker_host = &self.image.runtime.docker_host;
        let usage = self.containers.container_usage(docker_host, &self.name);
        let (reading, usage) = match usage.await {
            Ok(usage) => {
                let bytes = usage.as_ref().map_or(0, |usage| usage.memory);
                let at = Instant::now();
                (ContainerReading::Read { bytes, at }, usage)
            }
            Err(_) => (ContainerReading::Unread, None),
        };
        self.seeds.record_container(&self.repository, reading);
        usage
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
        let container = (docker_host.as_str(), self.name.as_str());
        remove_until_gone(self.containers, container, (&self.marker, self.alerts)).await;
        self.seeds.forget_container(&self.repository);
        forget_launch(&self.marker);
    }
}

/// Remove the container of a step of the seed of `repository`, in
/// `layout`, that an earlier daemon's end left running, on the API its
/// record names. The name is the same for every build of the repository.
/// Without a record, every container a build started has gone.
pub(super) async fn remove_leftover(
    (containers, seeds, alerts): (&dyn Containers, &Seeds, &dyn RemovalAlerts),
    (repository, layout): (&RepositoryId, &Layout),
) {
    let marker = layout.container_marker();
    let Ok(docker_host) = fs::read_to_string(&marker) else {
        return;
    };
    // The container may run until its removal succeeds, holding memory no
    // sample reads, so the work counts as unread meanwhile.
    seeds.record_container(repository, ContainerReading::Unread);
    let name = container_name(repository);
    remove_until_gone(containers, (&docker_host, &name), (&marker, alerts)).await;
    seeds.forget_container(repository);
    forget_launch(&marker);
}

/// Delete the record of a launch whose container is gone; one left behind
/// only costs a removal of a container that has gone.
fn forget_launch(marker: &Path) {
    if let Err(error) = shoal_core::shoal_dirs::remove_file(marker) {
        log!("{}: {error:#}", marker.display());
    }
}

/// How many removals of a container fail before the user hears of it.
const ALERTED_AFTER_FAILURES: u32 = 5;

/// Who hears of a container whose removal keeps failing.
pub(super) trait RemovalAlerts: Send + Sync {
    fn removal_fails(&self, message: String) -> BoxFuture<'_, ()>;
}

impl RemovalAlerts for Notifications {
    fn removal_fails(&self, message: String) -> BoxFuture<'_, ()> {
        let alert = NewAlert::shoal(AlertKind::SeedFailed, About::named(None), message);
        Box::pin(self.notify_user(alert))
    }
}

/// Remove the container `name` on the API at `docker_host`, trying again
/// until the runtime confirms it gone, so whoever waits for this, a build
/// holding its gate or a seed's removal, goes on only once nothing writes
/// to the worktree and the caches it mounts. Once the removal keeps
/// failing, `alerts` tells the user, who may delete the launch record at
/// `marker` to give the container up.
async fn remove_until_gone(
    containers: &dyn Containers,
    (docker_host, name): (&str, &str),
    (marker, alerts): (&Path, &dyn RemovalAlerts),
) {
    let failures = std::sync::atomic::AtomicU32::new(0);
    shoal_retry::until_ok(removal_delays(), || async {
        if !marker.exists() {
            log!("seed build container {name}: its launch record is gone; giving it up");
            return Ok(());
        }
        let removed = containers.remove_container(docker_host, name).await;
        if let Err(error) = &removed {
            log!("seed build container {name}: {error:#}; removing it again");
            let failed = failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if failed == ALERTED_AFTER_FAILURES {
                let message = removal_failure((docker_host, name), marker, error);
                alerts.removal_fails(message).await;
            }
        }
        removed
    })
    .await
}

fn removal_failure(
    (docker_host, name): (&str, &str),
    marker: &Path,
    error: &anyhow::Error,
) -> String {
    format!(
        "Could not remove the seed build container {name} through the container API at \
         {docker_host}: {error:#}. The seed's builds, and removing or moving its repository, \
         wait until it is gone, and Shoal keeps trying. Remove the container through that \
         runtime. If that runtime is gone for good and no container of that name runs, \
         delete {} to give the container up.",
        marker.display()
    )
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
    (mounts, worktree): (&[Mount], &Path),
    names: impl Iterator<Item = &'a str>,
    argv: &[OsString],
) -> Result<Vec<OsString>> {
    let mut run: Vec<OsString> = (image.runtime.cli_argv().into_iter())
        .map(OsString::from)
        .collect();
    // An image's entrypoint would take the step's command as its arguments,
    // as `cargo` would `cargo build`; the step's command runs alone.
    run.extend(["run", "--pull=never", "--entrypoint=", "--name", name].map(OsString::from));
    for mount in mounts {
        let path = mount_path(&mount.path)?;
        let options = if mount.read_only { ":ro" } else { "" };
        run.extend(["--volume".into(), format!("{path}:{path}{options}").into()]);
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
