use super::{Filesystem, Manager, Workspace, log};
use crate::{daemon::notifications::AlertKind, model::Space};
use shoal_protocol::cleanup::OutputOutcome;
use shoal_repositories::seed::reset::Measurements;
use std::{io, os::unix::fs::MetadataExt, path::Path};

pub(super) struct Resets<'a> {
    measurements: &'a mut Measurements,
    names: Vec<String>,
    bytes: u64,
}

impl<'a> Resets<'a> {
    pub fn new(measurements: &'a mut Measurements) -> Self {
        Self {
            measurements,
            names: Vec::new(),
            bytes: 0,
        }
    }

    pub async fn run(
        &mut self,
        manager: &Manager,
        workspaces: &[Workspace],
        filesystem: &mut Filesystem,
        target: u64,
        available: impl Fn(&Path) -> io::Result<u64>,
    ) -> io::Result<()> {
        purge_leftovers(manager, filesystem, target, &available).await?;
        delete_kept_snapshots(manager, filesystem, target, &available).await?;
        if filesystem.free >= target {
            return Ok(());
        }
        let spaces = reset_targets(manager, workspaces, filesystem.device).await;
        let repositories = &manager.repositories;
        let mut plans = repositories
            .plan_disk_resets(manager, spaces, self.measurements)
            .await;
        while let Some(report) = repositories
            .reset_next_output(manager, &mut plans, filesystem.free, target)
            .await
        {
            match report.outcome {
                OutputOutcome::Reset { bytes } => {
                    self.names.push(report.space.to_string());
                    self.bytes = self.bytes.saturating_add(bytes);
                }
                OutputOutcome::Failed(error) => log!(
                    "disk space output cleanup for {} failed: {error}",
                    report.space
                ),
                OutputOutcome::Skipped(_) => continue,
            }
            filesystem.free = available(&filesystem.path)?;
        }
        Ok(())
    }

    pub async fn announce(self, manager: &Manager) {
        if self.names.is_empty() {
            return;
        }
        let message = format!(
            "Shoal reset build outputs to the seed for {} to free an estimated {:.1} GiB of disk space.",
            self.names.join(", "),
            self.bytes as f64 / f64::from(1 << 30),
        );
        manager
            .coordination
            .notify(manager, None, AlertKind::DiskOutputsReset, message)
            .await;
    }
}

async fn purge_leftovers(
    manager: &Manager,
    filesystem: &mut Filesystem,
    target: u64,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> io::Result<()> {
    let repositories = &manager.repositories;
    for repo in repositories.list() {
        if filesystem.free >= target {
            break;
        }
        if repositories.purge_reset_on(&repo, filesystem.device).await {
            filesystem.free = available(&filesystem.path)?;
        }
    }
    Ok(())
}

/// Delete the seeds' kept snapshots on the filesystem, which only older
/// branches start from, before resetting any workspace's outputs.
async fn delete_kept_snapshots(
    manager: &Manager,
    filesystem: &mut Filesystem,
    target: u64,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> io::Result<()> {
    let repositories = &manager.repositories;
    for repo in repositories.list() {
        if filesystem.free >= target {
            break;
        }
        if (repositories.delete_kept_snapshots_on(&repo, filesystem.device)).await {
            filesystem.free = available(&filesystem.path)?;
        }
    }
    Ok(())
}

async fn reset_targets(manager: &Manager, workspaces: &[Workspace], device: u64) -> Vec<Space> {
    let mounted = accessible_workspaces(manager, workspaces).await;
    let mut targets = Vec::new();
    for mut space in candidates(device, mounted.into_iter()) {
        match manager.spaces.agent_of(&space.id).await {
            Ok(agent) => {
                space.agent = agent;
                targets.push(space);
            }
            Err(error) => log!(
                "disk cleanup could not find the agent of {}: {error:#}",
                space.name
            ),
        }
    }
    targets
}

async fn accessible_workspaces<'a>(
    manager: &Manager,
    workspaces: &'a [Workspace],
) -> Vec<(u64, &'a Workspace)> {
    let mut mounted = Vec::new();
    for ws in workspaces {
        if manager
            .file_access
            .sweep_skips(&manager.notifications, &ws.path)
            .await
        {
            continue;
        }
        let path = ws.path.clone();
        let device = shoal_core::fsutil::off_runtime::run(move || Ok(path.metadata()?.dev()));
        match manager
            .file_access
            .checked(&manager.notifications, &ws.path, device)
            .await
        {
            Ok(on) => mounted.push((on, ws)),
            Err(error) => log!("disk space cleanup could not read {}: {error:#}", ws.name),
        }
    }
    mounted
}

fn candidates<'a>(
    device: u64,
    workspaces: impl Iterator<Item = (u64, &'a Workspace)>,
) -> Vec<Space> {
    workspaces
        .filter(|(on, _)| *on == device)
        .map(|(_, ws)| Space::from(ws.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
