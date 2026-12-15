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
}

pub(super) async fn run(manager: Arc<Manager>) {
    let mut monitor = Monitor {
        reserve: Some(Reserve::new(&manager.paths.state)),
        ..Monitor::default()
    };
    loop {
        let poll = manager.config().machine.overload.poll_seconds;
        tokio::time::sleep(Duration::from_secs(poll)).await;
        let _operation = manager.gates.operation().await;
        let checked = monitor.check(
            &manager,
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
        let state_critical = protect(manager, settings, &low).await;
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
        let healthy = !stopped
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
        if recovered && !stopped && generation == manager.config_state.generation() {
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
    manager.config_state.publish_disk_reading(None);
    manager.agents.agent_queue().stop_for_disk_space();
    Reserve::new(&manager.paths.state).release_or_log();
    if let Err(error) = stop_executions(manager, settings, critical).await {
        log!("disk space protection: {error:#}");
    }
    true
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
