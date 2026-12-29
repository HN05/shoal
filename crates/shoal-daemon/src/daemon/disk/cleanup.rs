use super::{CLEANUP_INTERVAL, Disk, Filesystem, Manager, Workspace, log, outputs::Resets};
use crate::{
    caches::Layout,
    daemon::{notifications::AlertKind, spaces::removal_notices::Cleanup},
    model::{EventCause, Repository, Space},
};
use anyhow::Result;
use shoal_protocol::cleanup::Emptying;
use shoal_repositories::seed::reset::Measurements;
use std::collections::HashMap;
use std::{
    io,
    path::{Path, PathBuf},
};
use tokio::time::Instant;

#[derive(Default)]
pub(super) struct Sweep {
    measurements: Measurements,
    attempts: HashMap<u64, Attempt>,
}

struct Attempt {
    at: Instant,
    full: bool,
}

impl Sweep {
    pub async fn run(
        &mut self,
        manager: &Manager,
        settings: &Disk,
        workspaces: &[Workspace],
        low: Vec<Filesystem>,
        now: Instant,
        available: impl Fn(&Path) -> io::Result<u64>,
    ) -> (Vec<Filesystem>, Option<PathBuf>) {
        self.attempts
            .retain(|_, attempt| now.duration_since(attempt.at) < CLEANUP_INTERVAL);
        let mut missing = None;
        let mut readable = Vec::with_capacity(low.len());
        let mut resets = Resets::new(&mut self.measurements);
        for mut filesystem in low {
            let full = filesystem.free < settings.cleanup_free_bytes();
            let device = filesystem.device;
            if self
                .attempts
                .get(&device)
                .is_some_and(|last| last.full || !full)
            {
                readable.push(filesystem);
                continue;
            }
            self.attempts.insert(device, Attempt { at: now, full });
            if clean_up(
                manager,
                settings,
                workspaces,
                &mut filesystem,
                &available,
                &mut resets,
            )
            .await
            {
                if filesystem.free >= settings.reset_free_bytes() {
                    self.attempts.remove(&device);
                }
                readable.push(filesystem);
            } else {
                missing.get_or_insert(filesystem.path);
            }
        }
        resets.announce(manager).await;
        (readable, missing)
    }
}

/// Free space on the filesystem, from what loses nothing to idle workspaces
/// and unused caches, and whether its reading is current. A failed step ends
/// the pass with a fresh reading, so a cleanup failure never keeps critical
/// space from stopping executions.
async fn clean_up(
    manager: &Manager,
    settings: &Disk,
    workspaces: &[Workspace],
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
    resets: &mut Resets<'_>,
) -> bool {
    let cleaned = async {
        if filesystem.free < settings.cleanup_free_bytes() {
            delete_fetched(manager, filesystem, &available).await?;
            delete_xcode_leftovers(manager, filesystem, &available).await?;
        }
        resets
            .run(
                manager,
                workspaces,
                filesystem,
                settings.reset_free_bytes(),
                &available,
            )
            .await?;
        if filesystem.free >= settings.cleanup_free_bytes() {
            return Ok(());
        }
        free_space(manager, settings, workspaces, filesystem, &available).await?;
        evict_actions_entries(manager, settings, filesystem, &available).await?;
        empty_caches(manager, settings, filesystem, &available).await?;
        delete_results(manager, settings, filesystem, &available).await
    }
    .await;
    let Err(error) = cleaned else {
        return true;
    };
    log!(
        "disk space cleanup at {}: {error:#}",
        filesystem.path.display()
    );
    match available(&filesystem.path) {
        Ok(free) => {
            filesystem.free = free;
            true
        }
        Err(error) => {
            log!("disk space reading {}: {error}", filesystem.path.display());
            false
        }
    }
}

/// Delete the copies of files fetched from other machines on the
/// filesystem, which those machines keep, so it goes before any workspace.
async fn delete_fetched(
    manager: &Manager,
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    if manager
        .spaces
        .delete_fetched_in(manager, |path| filesystem.holds(path))
        .await
    {
        filesystem.free = available(&filesystem.path)?;
    }
    Ok(())
}

/// Delete the Xcode data that removed workspaces left on the filesystem,
/// which loses nothing, so it goes before any workspace.
async fn delete_xcode_leftovers(
    manager: &Manager,
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    let mut deleted = false;
    for repo in manager.repositories.list() {
        deleted |= manager
            .spaces
            .delete_xcode_leftovers(manager, &repo, |path| filesystem.holds(path))
            .await;
    }
    if deleted {
        filesystem.free = available(&filesystem.path)?;
    }
    Ok(())
}

/// Remove cleanup candidates on the filesystem until it has enough space.
async fn free_space(
    manager: &Manager,
    settings: &Disk,
    workspaces: &[Workspace],
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    let users = crate::process::DirectoryUsers::default();
    for workspace in workspaces {
        if filesystem.free >= settings.cleanup_free_bytes() {
            break;
        }
        if !filesystem.holds(&workspace.path) {
            continue;
        }
        let space = Space::from(workspace.clone());
        let snapshot = match crate::daemon::cleanup::candidate(manager, &space, &users).await {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => continue,
            Err(error) => {
                log!("disk space cleanup skipped {}: {error:#}", workspace.name);
                continue;
            }
        };
        let removal =
            (manager
                .spaces
                .remove_unused(manager, &space, snapshot, EventCause::DiskSpace))
            .await;
        if matches!(removal, Ok(false)) {
            continue;
        }
        let described = filesystem.describe();
        let cleanup = Cleanup::DiskSpace(&described);
        // A full disk can fail recording the retention; the notice still goes out.
        if let Err(recording) = manager
            .spaces
            .announce_removal(manager, workspace, cleanup, &removal)
            .await
        {
            log!(
                "disk space cleanup could not record retaining {}: {recording:#}",
                workspace.name
            );
        }
        filesystem.free = available(&filesystem.path)?;
    }
    Ok(())
}

/// Delete the `actions/cache` entries on the filesystem that jobs used
/// least recently, across its repositories, until it has enough space.
/// Each is disposable, so only the log records it, and an entry that
/// fails to go leaves the others to try.
async fn evict_actions_entries(
    manager: &Manager,
    settings: &Disk,
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    if filesystem.free >= settings.cleanup_free_bytes() {
        return Ok(());
    }
    let repositories: Vec<Repository> = (manager.repositories.list().into_iter())
        .filter(|repo| caches_on(repo, filesystem))
        .collect();
    let order = tokio::task::spawn_blocking(move || {
        shoal_runner::actions_cache::eviction_order(&repositories)
    });
    let mut deleted = 0;
    for entry in order.await? {
        if filesystem.free >= settings.cleanup_free_bytes() {
            break;
        }
        if let Err(error) = tokio::task::spawn_blocking(move || entry.delete()).await? {
            log!("disk space cleanup could not delete an actions cache entry: {error:#}");
            continue;
        }
        deleted += 1;
        filesystem.free = available(&filesystem.path)?;
    }
    if deleted > 0 {
        log!(
            "disk space cleanup deleted {deleted} actions cache entries; {}",
            filesystem.describe()
        );
    }
    Ok(())
}

/// Empty shared caches on the filesystem that nothing is using until it has
/// enough space.
async fn empty_caches(
    manager: &Manager,
    settings: &Disk,
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    for repo in manager.repositories.list() {
        if filesystem.free >= settings.cleanup_free_bytes() {
            break;
        }
        if !caches_on(&repo, filesystem) {
            continue;
        }
        let name = repo.display_name();
        let emptying = manager.repositories.empty_caches(&repo, false).await;
        if let Some((kind, message)) = emptying_notice(name, emptying, filesystem) {
            manager
                .coordination
                .notify(manager, None, kind, message)
                .await;
        }
        // Even caches it reports as busy or absent may have had leftovers purged.
        filesystem.free = available(&filesystem.path)?;
    }
    Ok(())
}

/// Delete the files kept for removed workspaces and removed chats on the
/// filesystem, the oldest first, until it has enough space. They go last: unlike what the
/// steps before delete, they may exist nowhere else.
async fn delete_results(
    manager: &Manager,
    settings: &Disk,
    filesystem: &mut Filesystem,
    available: impl Fn(&Path) -> io::Result<u64>,
) -> Result<()> {
    for space in manager.spaces.kept_results().await? {
        if filesystem.free >= settings.cleanup_free_bytes() {
            break;
        }
        let deleted = manager
            .spaces
            .delete_results_in(manager, &space, |path| filesystem.holds(path))
            .await;
        let (kind, message) = match deleted {
            Ok(false) => continue,
            Ok(true) => {
                log!(
                    "disk space cleanup deleted the kept files of {}",
                    space.name
                );
                (
                    AlertKind::ResultsDeleted,
                    format!(
                        "Deleted the kept files of {}, for disk space; {}",
                        space.name,
                        filesystem.describe()
                    ),
                )
            }
            Err(error) => (
                AlertKind::CleanupFailed,
                format!(
                    "Disk space cleanup could not delete the kept files of {}: {error:#}",
                    space.name
                ),
            ),
        };
        manager
            .coordination
            .notify(manager, None, kind, message)
            .await;
        filesystem.free = available(&filesystem.path)?;
    }
    Ok(())
}

/// Whether the repository keeps its shared caches on the filesystem.
fn caches_on(repo: &Repository, filesystem: &Filesystem) -> bool {
    filesystem.holds(Layout::of(repo).root())
}

/// The notification for emptying a repository's caches, if it did anything
/// worth telling the user.
fn emptying_notice(
    name: &str,
    emptying: Result<Option<Emptying>>,
    filesystem: &Filesystem,
) -> Option<(AlertKind, String)> {
    match emptying {
        Ok(Some(Emptying::Emptied { caches })) => {
            log!("disk space cleanup emptied caches of {name}");
            Some((
                AlertKind::CachesEmptied,
                format!(
                    "Emptied caches of {name} for disk space: {}; {}",
                    caches.join(", "),
                    filesystem.describe()
                ),
            ))
        }
        Ok(_) => None,
        Err(error) => {
            log!("disk space cleanup kept caches of {name}: {error:#}");
            Some((
                AlertKind::CleanupFailed,
                format!("Disk space cleanup could not empty caches of {name}: {error:#}"),
            ))
        }
    }
}
