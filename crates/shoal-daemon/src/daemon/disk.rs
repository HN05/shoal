//! Disk protection, which keeps free space on the filesystems holding
//! workspaces and daemon state, in the order `docs/design/protection.md`
//! gives.
mod cleanup;
mod stops;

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
use cleanup::clean_up_all;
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
    last_cleanup: Option<Instant>,
    warnings: Warnings,
}

pub(super) async fn run(manager: Arc<Manager>) {
    let mut monitor = Monitor::default();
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
            // Re-enabling waits for a fresh reading before recovery.
            manager.config_state.publish_disk_reading(None);
            return Ok(());
        }
        let workspaces = manager.spaces.list_workspaces().await?;
        let (mut low, complete) = sample(&manager.paths.state, &workspaces, &available);
        // A failed reading prevents agent recovery.
        let recovered = complete
            && low
                .iter()
                .all(|filesystem| filesystem.free >= settings.cleanup_free_bytes());
        manager
            .config_state
            .publish_disk_reading(recovered.then_some(generation));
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
        low.retain(|filesystem| filesystem.free < settings.cleanup_free_bytes());
        if self
            .last_cleanup
            .is_none_or(|last| now.duration_since(last) >= CLEANUP_INTERVAL)
        {
            let (readable, complete) =
                clean_up_all(manager, settings, &workspaces, low, &available).await;
            let exhausted = !complete
                || readable
                    .iter()
                    .any(|filesystem| filesystem.free < settings.cleanup_free_bytes());
            self.last_cleanup = exhausted.then_some(now);
            low = readable;
        }
        if let Some(critical) = low
            .iter()
            .find(|filesystem| filesystem.free < settings.stop_free_bytes())
        {
            stop_executions(manager, settings, critical).await?;
        }
        Ok(())
    }
}

/// One reading per filesystem holding daemon state or a workspace, and whether
/// every reading succeeded. A failed reading never authorizes removal, so that
/// filesystem is skipped. A deleted workspace awaits cleanup and is skipped
/// without failing the sample; daemon state must be readable.
fn sample(
    state: &Path,
    workspaces: &[Workspace],
    available: impl Fn(&Path) -> io::Result<u64>,
) -> (Vec<Filesystem>, bool) {
    let mut filesystems: Vec<Filesystem> = Vec::new();
    let mut complete = true;
    let paths = std::iter::once(state).chain(workspaces.iter().map(|w| w.path.as_path()));
    for (index, path) in paths.enumerate() {
        let device = match path.metadata() {
            Ok(metadata) => metadata.dev(),
            Err(error) => {
                if index == 0 || error.kind() != io::ErrorKind::NotFound {
                    log!("disk space reading {}: {error}", path.display());
                    complete = false;
                }
                continue;
            }
        };
        if filesystems.iter().any(|f| f.device == device) {
            continue;
        }
        match available(path) {
            Ok(free) => filesystems.push(Filesystem {
                device,
                path: path.to_owned(),
                free,
            }),
            Err(error) => {
                log!("disk space reading {}: {error}", path.display());
                complete = false;
            }
        }
    }
    (filesystems, complete)
}

#[cfg(test)]
mod tests;
