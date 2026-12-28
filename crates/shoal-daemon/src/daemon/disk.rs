//! Disk protection, which keeps free space on the filesystems holding
//! workspaces and daemon state, in the order `docs/design/protection.md`
//! gives.
mod cleanup;
mod outputs;
mod reserve;
mod status;
mod stops;
use crate::model::DiskProblem;
pub(crate) use reserve::Reserve;

use anyhow::Result;
use std::{
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::time::Instant;

use super::{
    Manager,
    warnings::{self, Signal},
};
use crate::{
    config::overload::{Disk, Overload},
    daemon::log,
    model::Workspace,
};
use cleanup::Sweep;
use stops::stop_executions;

/// Each pass inspects every workspace, so a pass that could not free enough
/// space repeats at the idle sweep's pace.
const CLEANUP_INTERVAL: Duration = Duration::from_secs(30);

/// A sampled filesystem, named by the first monitored path on it.
struct Filesystem {
    device: u64,
    path: PathBuf,
    free: u64,
}

impl Filesystem {
    /// Whether `path` exists on this filesystem.
    fn holds(&self, path: &Path) -> bool {
        path.metadata().map(|metadata| metadata.dev()).ok() == Some(self.device)
    }

    /// What tells this filesystem from others, whichever path names it.
    fn identity(&self) -> String {
        self.device.to_string()
    }

    fn describe(&self) -> String {
        format!(
            "{:.1} GiB available at {}",
            self.free as f64 / f64::from(1 << 30),
            self.path.display()
        )
    }
}

#[derive(Default)]
pub struct Monitor {
    sweep: Sweep,
    reserve: Option<Reserve>,
    incidents: Option<tokio::sync::watch::Receiver<()>>,
}

pub(super) async fn run(manager: Arc<Manager>) {
    let (incident, incidents) = tokio::sync::watch::channel(());
    tokio::join!(
        watch_state(&manager, incident),
        monitor(&manager, incidents)
    );
}

async fn watch_state(manager: &Manager, incident: tokio::sync::watch::Sender<()>) {
    let mut full = manager.store.watch_storage_full();
    loop {
        let poll = manager.config().machine.overload.poll_seconds;
        let failed = tokio::select! {
            _ = full.changed() => true,
            () = tokio::time::sleep(Duration::from_secs(poll)) => false,
        };
        let config = manager.config();
        let disk = &config.machine.overload.disk;
        if !disk.enabled {
            continue;
        }
        let state = &manager.paths.state;
        let free = manager.host.available_bytes(state).ok();
        if failed || free.is_some_and(|free| free < disk.stop_free_bytes()) {
            emergency(
                manager,
                stops::disk_stop(disk, state, free.unwrap_or_default()),
            );
            let problem = if failed {
                DiskProblem::StoreWriteFailed
            } else {
                DiskProblem::LowSpace
            };
            status::publish(manager, disk, state, free, problem, false);
            incident.send_replace(());
            tokio::time::sleep(Duration::from_secs(poll)).await;
        }
    }
}

async fn monitor(manager: &Manager, incidents: tokio::sync::watch::Receiver<()>) {
    let mut monitor = Monitor {
        reserve: Some(manager.disk_reserve.clone()),
        incidents: Some(incidents.clone()),
        ..Monitor::default()
    };
    let mut wake = incidents;
    loop {
        let poll = manager.config().machine.overload.poll_seconds;
        tokio::select! {
            _ = wake.changed() => {},
            () = tokio::time::sleep(Duration::from_secs(poll)) => {},
        }
        let _operation = manager.gates.operation().await;
        let checked = monitor.check(manager, Instant::now(), |path| {
            manager.host.available_bytes(path)
        });
        if let Err(error) = manager.slow_record.pass("disk space", checked).await {
            manager.config_state.publish_disk_reading(None);
            log!("disk space monitor: {error:#}");
        }
    }
}

impl Monitor {
    pub async fn check(
        &mut self,
        manager: &Manager,
        now: Instant,
        available: impl Fn(&Path) -> io::Result<u64>,
    ) -> Result<()> {
        // Before the config: a reload in between makes this reading stale.
        let generation = manager.config_state.generation();
        let config = manager.config();
        let settings = &config.machine.overload.disk;
        if !settings.enabled {
            if let Some(reserve) = &self.reserve {
                reserve.release_or_log();
            }
            manager.runner.finish_disk_stops(manager).await;
            manager.agents.agent_queue().end_disk_emergency();
            manager.disk_status.send_replace(None);
            // Re-enabling waits for a fresh reading before recovery.
            manager.config_state.publish_disk_reading(None);
            return Ok(());
        }
        let (mut low, mut complete) = sample(&manager.paths.state, &available);
        let mut missing = (!complete).then_some(manager.paths.state.as_path());
        let interrupted = self.incidents.as_mut().is_some_and(|events| {
            let pending = events.has_changed().unwrap_or(false);
            events.borrow_and_update();
            pending
        });
        let state_critical = if interrupted {
            if let Some(state) = low.first() {
                stop_writers(manager, settings, state).await;
            }
            true
        } else {
            protect(manager, settings, &low).await
        };
        let workspaces = manager.spaces.list_workspaces().await?;
        for workspace in &workspaces {
            if !read_path(&mut low, &workspace.path, false, &available) {
                complete = false;
                missing.get_or_insert(&workspace.path);
            }
        }
        let stopped = state_critical || protect(manager, settings, &low).await;
        if !complete
            || low
                .iter()
                .any(|filesystem| filesystem.free < settings.cleanup_free_bytes())
        {
            manager.config_state.publish_disk_reading(None);
        }
        warn_of_low_space(manager, &config.machine.overload, &low, complete).await;
        low.retain(|filesystem| filesystem.free < settings.reset_free_bytes());
        let (low, failed_reading) = self
            .sweep
            .run(manager, settings, &workspaces, low, now, &available)
            .await;
        let settled = !stopped && manager.runner.finish_disk_stops(manager).await;
        let healthy = !self
            .incidents
            .as_ref()
            .is_some_and(|events| events.has_changed().unwrap_or(true))
            && settled
            && complete
            && failed_reading.is_none()
            && low
                .iter()
                .all(|filesystem| filesystem.free >= settings.cleanup_free_bytes());
        let recovered = match (healthy, self.reserve.clone()) {
            (true, Some(reserve)) => {
                let config = config.clone();
                tokio::task::spawn_blocking(move || reserve.ready(&config.machine.overload.disk))
                    .await?
            }
            _ => healthy,
        };
        if self
            .incidents
            .as_ref()
            .is_some_and(|events| events.has_changed().unwrap_or(true))
        {
            if let Some(reserve) = &self.reserve {
                reserve.release_or_log();
            }
            return Ok(());
        }
        if healthy && !recovered {
            status::publish(
                manager,
                settings,
                &manager.paths.state,
                available(&manager.paths.state).ok(),
                DiskProblem::ReserveUnavailable,
                false,
            );
        }
        let missing = missing.or(failed_reading.as_deref());
        let recovered = status::update(manager, settings, &low, missing, recovered).await
            && !self
                .incidents
                .as_ref()
                .is_some_and(|events| events.has_changed().unwrap_or(true));
        manager
            .config_state
            .publish_disk_reading(recovered.then_some(generation));
        if recovered && generation == manager.config_state.generation() {
            manager.disk_status.send_replace(None);
            manager.agents.agent_queue().end_disk_emergency();
        } else if !stopped {
            protect(manager, settings, &low).await;
        }
        Ok(())
    }
}

/// Warn agents of the filesystem with the least free space among those
/// below the warning level, and end the warning about each that `complete`
/// readings find well above it, or no longer find.
async fn warn_of_low_space(
    manager: &Manager,
    settings: &Overload,
    filesystems: &[Filesystem],
    complete: bool,
) {
    let level = match settings.warning.enabled {
        true => settings.warning.disk_free_bytes(),
        false => 0,
    };
    if complete {
        // Free space wavers around the level while builds write.
        let cleared = level + level / 4;
        let lasts = |cause: &str| {
            let mut low = filesystems.iter().filter(|fs| fs.free < cleared);
            low.any(|fs| fs.identity() == cause)
        };
        warnings::clear(&manager.agents, Signal::Disk, lasts).await;
    }
    let low = filesystems.iter().filter(|fs| fs.free < level);
    if let Some(lowest) = low.min_by_key(|fs| fs.free) {
        let warning = warnings::disk(settings, lowest.identity(), &lowest.describe());
        warnings::warn(&manager.agents, manager, Signal::Disk, &warning).await;
    }
}

async fn protect(manager: &Manager, settings: &Disk, filesystems: &[Filesystem]) -> bool {
    let Some(critical) = filesystems
        .iter()
        .find(|fs| fs.free < settings.stop_free_bytes())
    else {
        return false;
    };
    emergency(
        manager,
        stops::disk_stop(settings, &critical.path, critical.free),
    );
    status::publish(
        manager,
        settings,
        &critical.path,
        Some(critical.free),
        DiskProblem::LowSpace,
        false,
    );
    stop_writers(manager, settings, critical).await;
    true
}

fn emergency(manager: &Manager, stop: shoal_daemon_base::jobs::JobStop) {
    manager.config_state.publish_disk_reading(None);
    let queue = manager.agents.agent_queue();
    queue.stop_for_disk_space();
    let protection = super::agents::Protection {
        cause: stop.clone().cause(),
        between_turns: false,
    };
    manager.runner.plan_disk_stops(stop);
    queue.signal_disk_stop(protection);
    manager.disk_reserve.release_or_log();
}

async fn stop_writers(manager: &Manager, settings: &Disk, critical: &Filesystem) {
    let (result, _) = tokio::join!(
        stop_executions(manager, settings, critical),
        manager.runner.finish_disk_stops(manager)
    );
    if let Err(error) = result {
        log!("disk space protection: {error:#}");
    }
}

fn sample(state: &Path, available: impl Fn(&Path) -> io::Result<u64>) -> (Vec<Filesystem>, bool) {
    let mut filesystems = Vec::new();
    let complete = read_path(&mut filesystems, state, true, &available);
    (filesystems, complete)
}

fn read_path(
    filesystems: &mut Vec<Filesystem>,
    path: &Path,
    required: bool,
    available: &impl Fn(&Path) -> io::Result<u64>,
) -> bool {
    let device = match path.metadata() {
        Ok(metadata) => metadata.dev(),
        Err(error) if !required && error.kind() == io::ErrorKind::NotFound => return true,
        Err(error) => {
            log!("disk space reading {}: {error}", path.display());
            return false;
        }
    };
    if filesystems.iter().any(|fs| fs.device == device) {
        return true;
    }
    match available(path) {
        Ok(free) => {
            filesystems.push(Filesystem {
                device,
                path: path.to_owned(),
                free,
            });
            true
        }
        Err(error) => {
            log!("disk space reading {}: {error}", path.display());
            false
        }
    }
}

#[cfg(test)]
mod tests;
