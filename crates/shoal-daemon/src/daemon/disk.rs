//! Disk protection, which keeps free space on the filesystems holding
//! workspaces and daemon state, in the order `docs/design/protection.md`
//! gives.
mod cleanup;
mod outputs;
mod reserve;
mod stops;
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
    warnings::{self, Signal, Warnings},
};
use crate::{config::overload::Disk, daemon::log, model::Workspace};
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
    warnings: Warnings,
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
        let free = crate::fsutil::disk_space::available_bytes(state).ok();
        if failed || free.is_some_and(|free| free < disk.stop_free_bytes()) {
            emergency(
                manager,
                stops::protection(disk, state, free.unwrap_or_default()),
            );
            incident.send_replace(());
            tokio::time::sleep(Duration::from_secs(poll)).await;
        }
    }
}

async fn monitor(manager: &Manager, incidents: tokio::sync::watch::Receiver<()>) {
    let mut monitor = Monitor {
        reserve: Some(Reserve::new(&manager.paths.state)),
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
        let checked = monitor.check(
            manager,
            Instant::now(),
            crate::fsutil::disk_space::available_bytes,
        );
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
            manager.agents.agent_queue().end_disk_emergency();
            // Re-enabling waits for a fresh reading before recovery.
            manager.config_state.publish_disk_reading(None);
            return Ok(());
        }
        let (mut low, mut complete) = sample(&manager.paths.state, &available);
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
            complete &= read_path(&mut low, &workspace.path, false, &available);
        }
        let stopped = state_critical || protect(manager, settings, &low).await;
        if !complete
            || low
                .iter()
                .any(|filesystem| filesystem.free < settings.cleanup_free_bytes())
        {
            manager.config_state.publish_disk_reading(None);
        }
        if config.machine.overload.warning.enabled
            && let Some(lowest) = low
                .iter()
                .filter(|filesystem| {
                    filesystem.free < config.machine.overload.warning.disk_free_bytes()
                })
                .min_by_key(|filesystem| filesystem.free)
        {
            let warning = warnings::disk(&config.machine.overload, &lowest.describe());
            self.warnings
                .warn(&manager.agents, manager, now, Signal::Disk, &warning)
                .await;
        }
        low.retain(|filesystem| filesystem.free < settings.reset_free_bytes());
        let count = low.len();
        let low = self
            .sweep
            .run(manager, settings, &workspaces, low, now, &available)
            .await;
        let healthy = !self
            .incidents
            .as_ref()
            .is_some_and(|events| events.has_changed().unwrap_or(true))
            && !stopped
            && complete
            && low.len() == count
            && low
                .iter()
                .all(|filesystem| filesystem.free >= settings.cleanup_free_bytes());
        let recovered = healthy
            && self
                .reserve
                .as_ref()
                .is_none_or(|reserve| reserve.ready(settings));
        manager
            .config_state
            .publish_disk_reading(recovered.then_some(generation));
        if recovered && generation == manager.config_state.generation() {
            manager.agents.agent_queue().end_disk_emergency();
        } else if !stopped {
            protect(manager, settings, &low).await;
        }
        Ok(())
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
        stops::protection(settings, &critical.path, critical.free),
    );
    stop_writers(manager, settings, critical).await;
    true
}

fn emergency(manager: &Manager, protection: super::agents::Protection) {
    manager.config_state.publish_disk_reading(None);
    manager.agents.agent_queue().signal_disk_stop(protection);
    Reserve::new(&manager.paths.state).release_or_log();
}

async fn stop_writers(manager: &Manager, settings: &Disk, critical: &Filesystem) {
    let cause = shoal_daemon_base::jobs::JobStop::DiskSpace {
        path: critical.path.clone(),
        free_bytes: critical.free,
        stop_gib: settings.stop_free_gib,
        resume_gib: settings.cleanup_free_gib,
    };
    let (result, ()) = tokio::join!(
        stop_executions(manager, settings, critical),
        manager.runner.stop_jobs_to_rerun(manager, cause)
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
