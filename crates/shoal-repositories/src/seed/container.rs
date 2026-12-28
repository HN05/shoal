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
    notifications::{About, AlertKind, Coordinators, Notifications},
};
use shoal_ids::repository_ids::RepositoryId;

use super::{
    Layout,
    image::SeedImage,
    state::{ContainerReading, SeedKey, Seeds},
};
use crate::daemon::Containers;

/// Steps run one at a time under one name.
pub(super) struct StepContainer<'a> {
    image: &'a SeedImage,
    name: String,
    mounts: Vec<Mount>,
    containers: &'a dyn Containers,
    marker: PathBuf,
    key: SeedKey,
    /// The container runs outside the work slice.
    seeds: &'a Seeds,
    alerts: &'a dyn RemovalAlerts,
    /// Denies the container's pushes, since the push gate's helper on the host
    /// is out of its reach.
    git_system: PathBuf,
}

/// Mounted at its host path, so the outputs and the paths they record are
/// those a job's workspace sees.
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
    /// It mounts the seed worktree, the repository's Git directory, `caches`
    /// and, read-only, the Git config that denies its pushes.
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
            name: container_name(repository, layout),
            mounts,
            containers,
            marker: layout.container_marker(),
            key: seed_key(repository, layout),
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
        (self.seeds).record_container(&self.key, ContainerReading::Unread);
        Ok(())
    }

    /// The variables of `environment` and the one [`Self::deny_pushes`] sets
    /// come from the CLI's own environment.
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

    /// Whatever the image's environment sets.
    pub(super) fn deny_pushes(&self, command: &mut tokio::process::Command) {
        command.env(SYSTEM, &self.git_system).env(NO_SYSTEM, "0");
    }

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
        self.seeds.record_container(&self.key, reading);
        usage
    }

    /// The container's state keeps it until its removal. A state that cannot be
    /// read counts as no kill.
    pub(super) async fn oom_killed(&self) -> bool {
        let docker_host = &self.image.runtime.docker_host;
        let killed = self
            .containers
            .container_oom_killed(docker_host, &self.name);
        killed.await.unwrap_or(false)
    }

    /// The container outlives the CLI that a stop or a deadline kills.
    pub(super) async fn remove(&self) {
        let docker_host = &self.image.runtime.docker_host;
        let container = (docker_host.as_str(), self.name.as_str());
        remove_until_gone(self.containers, container, (&self.marker, self.alerts)).await;
        self.seeds.forget_container(&self.key);
        forget_launch(&self.marker);
    }
}

/// The name is the same for every build of the seed. Without a
/// record, every container a build started has gone.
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
    let key = seed_key(repository, layout);
    seeds.record_container(&key, ContainerReading::Unread);
    let name = container_name(repository, layout);
    remove_until_gone(containers, (&docker_host, &name), (&marker, alerts)).await;
    seeds.forget_container(&key);
    forget_launch(&marker);
}

/// One left behind only costs a removal of a container that has gone.
fn forget_launch(marker: &Path) {
    if let Err(error) = shoal_core::shoal_dirs::remove_file(marker) {
        log!("{}: {error:#}", marker.display());
    }
}

const ALERTED_AFTER_FAILURES: u32 = 5;

pub(super) trait RemovalAlerts: Send + Sync {
    /// `step` is what the machine's owner can do about it.
    fn removal_fails(&self, message: String, step: String) -> BoxFuture<'_, ()>;
}

/// Tells the owner of this machine and the agents running on it.
pub(super) struct MachineAlerts<'a> {
    pub(super) notifications: &'a Notifications,
    pub(super) coordinators: &'a dyn Coordinators,
}

impl RemovalAlerts for MachineAlerts<'_> {
    fn removal_fails(&self, message: String, step: String) -> BoxFuture<'_, ()> {
        let alert =
            NewAlert::shoal(AlertKind::SeedFailed, About::named(None), message).for_owner(step);
        Box::pin(self.notifications.notify(self.coordinators, alert))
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
                let (message, step) = removal_failure((docker_host, name), marker, error);
                alerts.removal_fails(message, step).await;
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
) -> (String, String) {
    let message = format!(
        "Could not remove the seed build container {name} through the container API at \
         {docker_host}: {error:#}. The seed's builds, and removing or moving its repository, \
         wait until it is gone, and Shoal keeps trying."
    );
    let step = format!(
        "Remove the container through that runtime. If that runtime is gone for good and no \
         container of that name runs, delete {} to give the container up.",
        marker.display()
    );
    (message, step)
}

fn removal_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(60))
}

/// The earlier seed, which warmed no named cache, had one name for its
/// repository.
fn container_name(repository: &RepositoryId, layout: &Layout) -> String {
    match layout.cache() {
        Some(cache) => format!("shoal-seed-{repository}-{cache}"),
        None => format!("shoal-seed-{repository}"),
    }
}

fn seed_key(repository: &RepositoryId, layout: &Layout) -> SeedKey {
    SeedKey::new(repository, layout.cache().unwrap_or_default())
}

/// The container stays once it exits so its state can be read before its
/// removal. The variables `names` come from the CLI's own environment, so no
/// value shows on its command line.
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

/// `--volume` separates its fields by colons.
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
