use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::fsutil::off_runtime;
use shoal_daemon_base::log;
use shoal_git as git;
use shoal_protocol::model::Repository;
use shoal_refs::CommitId;

use super::{
    Layout, MANIFEST, SPARE, SPARE_STAGING, SPARE_TAKEN, SeedDir, Snapshot, build::Build,
    remove_snapshot_dir,
};
use crate::Repositories;

const KEPT: usize = 2;

const RETIRED: &str = ".old";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Older {
    pub dir: PathBuf,
    /// `None` once the repository lost its commit.
    pub same_inputs: Option<bool>,
}

/// At most [`KEPT`] of those whose build inputs differ from its own, newest
/// first. One with the same inputs shares the new snapshot's third-party
/// outputs, and one whose commit is gone cannot be compared with a worktree.
pub(super) fn retained(older: &[Older]) -> Vec<PathBuf> {
    (older.iter())
        .filter(|older| older.same_inputs == Some(false))
        .take(KEPT)
        .map(|older| older.dir.clone())
        .collect()
}

/// The caller holds the build slot.
pub(super) async fn retained_beside(
    worktree: &Path,
    snapshots: Vec<Snapshot>,
    tip: &CommitId,
    build: &Build,
) -> Result<Vec<PathBuf>> {
    let mut older = Vec::new();
    for snapshot in snapshots {
        let changed = git::seed::changed_between(worktree, snapshot.commit.as_str(), tip.as_str());
        let same_inputs =
            (changed.await.ok()).map(|changed| !changed.iter().any(|file| build.reads_input(file)));
        older.push(Older {
            dir: snapshot.dir,
            same_inputs,
        });
    }
    Ok(retained(&older))
}

impl Repositories {
    /// Read on the blocking pool under the stall check of the seed directory.
    pub(super) async fn snapshots(&self, layout: &Layout) -> Result<Vec<Snapshot>> {
        let path = layout.root().to_owned();
        let layout = layout.clone();
        let read = off_runtime::run(move || layout.snapshots());
        (self.file_access.checked(&self.notifications, &path, read)).await
    }

    /// The kept snapshots of each of the repository's seeds, unless a worktree
    /// clones from a snapshot of that seed now. Returns whether it deleted
    /// any.
    #[must_use = "Recheck free space after any deletion, even a partial one"]
    pub async fn delete_kept_snapshots_on(&self, repo: &Repository, device: u64) -> bool {
        let seeds = SeedDir::of(repo);
        let caches = off_runtime::run(move || seeds.caches()).await;
        let mut deleted = false;
        for cache in caches.unwrap_or_default() {
            let layout = Layout::of(repo, &cache);
            deleted |= self.delete_kept_of(repo, &layout, device).await;
        }
        deleted
    }

    async fn delete_kept_of(&self, repo: &Repository, layout: &Layout, device: u64) -> bool {
        let slot = self.seed_slot(repo, layout);
        let Some(changing) = slot.try_write_snapshot() else {
            return false;
        };
        let Some(cleanup) = self.kept_cleanup_on(repo, layout, device).await else {
            return false;
        };
        let retired = off_runtime::run(move || cleanup.retire()).await;
        drop(changing);
        let deleted = match retired {
            Ok(retired) => off_runtime::run(move || delete_retired(&retired)).await,
            Err(error) => Err(error),
        };
        if let Err(error) = deleted {
            let name = repo.display_name();
            log!("could not delete the kept seed snapshots of {name}: {error:#}");
        }
        true
    }

    /// Read under the stall check of the seed directory; none when there is
    /// nothing or the check failed.
    async fn kept_cleanup_on(
        &self,
        repo: &Repository,
        layout: &Layout,
        device: u64,
    ) -> Option<KeptCleanup> {
        let (layout, path) = (layout.clone(), layout.root().to_owned());
        let check = off_runtime::run(move || layout.kept_cleanup_on(device));
        let checked = self.file_access.checked(&self.notifications, &path, check);
        checked.await.unwrap_or_else(|error| {
            let name = repo.display_name();
            log!("could not check the kept seed snapshots of {name}: {error:#}");
            None
        })
    }
}

/// Those a build still keeps and those a build or an earlier cleanup retired
/// without deleting them.
#[derive(Debug)]
struct KeptCleanup {
    kept: Vec<PathBuf>,
    retired: Vec<PathBuf>,
}

impl KeptCleanup {
    /// Retires the kept snapshots so no worktree chooses them. Returns every
    /// retired directory to delete. Callers exclude readers.
    fn retire(self) -> Result<Vec<PathBuf>> {
        let mut retired = self.retired;
        for dir in self.kept {
            let name = retired_name(&dir);
            if !retired.contains(&name) {
                retired.push(name.clone());
            }
            remove_snapshot_dir(&name, &[])?;
            rename(&dir, &name)?;
        }
        Ok(retired)
    }
}

fn delete_retired(retired: &[PathBuf]) -> Result<()> {
    for dir in retired {
        remove_snapshot_dir(dir, &[])?;
    }
    Ok(())
}

impl Layout {
    pub(super) fn kept(&self) -> PathBuf {
        self.root().join("kept")
    }

    /// The current one first, then the kept ones newest first.
    pub fn snapshots(&self) -> Result<Vec<Snapshot>> {
        let current = Snapshot::open(self)?;
        let kept = (self.kept_dirs()?.into_iter())
            .map(|(_, dir)| Snapshot::read(&dir))
            .filter_map(Result::transpose);
        current.into_iter().map(Ok).chain(kept).collect()
    }

    /// Newest first.
    fn kept_dirs(&self) -> Result<Vec<(u64, PathBuf)>> {
        let entries = match fs::read_dir(self.kept()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error).context("list kept seed snapshots"),
        };
        let mut kept = Vec::new();
        for entry in entries {
            let entry = entry?;
            let number = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u64>().ok());
            if let Some(number) = number {
                kept.push((number, entry.path()));
            }
        }
        kept.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
        Ok(kept)
    }

    /// Keeps the current snapshot among `keep`, else retires it, and retires
    /// every kept snapshot `keep` lacks. Callers exclude readers.
    pub(super) fn shelve(&self, keep: &[PathBuf]) -> Result<()> {
        let kept = self.kept_dirs()?;
        for (_, dir) in &kept {
            if !keep.contains(dir) {
                let retired = retired_name(dir);
                remove_snapshot_dir(&retired, &[])?;
                rename(dir, &retired)?;
            }
        }
        let current = self.snapshot();
        if !current.exists() {
            return Ok(());
        }
        if keep.contains(&current) {
            let next = kept.first().map_or(0, |(number, _)| number + 1);
            fs::create_dir_all(self.kept())?;
            let shelved = self.kept().join(next.to_string());
            rename(&current, &shelved)?;
            retire_spares(&shelved)
        } else {
            remove_snapshot_dir(&self.retired(), &[])?;
            rename(&current, &self.retired())
        }
    }

    /// A seed directory Shoal did not create is refused.
    fn kept_cleanup_on(&self, device: u64) -> Result<Option<KeptCleanup>> {
        use std::os::unix::fs::MetadataExt;
        match self.kept().symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("read kept seed snapshots"),
            Ok(metadata) if metadata.dev() != device => return Ok(None),
            Ok(_) => {}
        }
        self.ensure_owned()?;
        let kept: Vec<PathBuf> = self.kept_dirs()?.into_iter().map(|(_, dir)| dir).collect();
        let retired: Vec<PathBuf> = (self.kept_entries()?.into_iter())
            .filter(|dir| is_retired(dir))
            .collect();
        Ok((!kept.is_empty() || !retired.is_empty()).then_some(KeptCleanup { kept, retired }))
    }

    pub(super) fn remove_retired_kept(&self) -> Result<()> {
        let retired: Vec<PathBuf> = (self.kept_entries()?.into_iter())
            .filter(|dir| is_retired(dir))
            .collect();
        delete_retired(&retired)
    }

    pub(super) fn remove_kept(&self) -> Result<()> {
        for dir in self.kept_entries()? {
            remove_snapshot_dir(&dir, &[])?;
        }
        match fs::remove_dir(self.kept()) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).context("remove kept seed snapshots")
            }
            _ => Ok(()),
        }
    }

    fn kept_entries(&self) -> Result<Vec<PathBuf>> {
        match fs::read_dir(self.kept()) {
            Ok(entries) => (entries.map(|entry| Ok(entry?.path()))).collect(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error).context("list kept seed snapshots"),
        }
    }
}

/// Only the current snapshot uses spares. The retired directory gets a copy
/// of its manifest, so their deletion destroys the subvolumes it records.
fn retire_spares(dir: &Path) -> Result<()> {
    let retired = retired_name(dir);
    remove_snapshot_dir(&retired, &[])?;
    fs::create_dir(&retired)?;
    fs::copy(dir.join(MANIFEST), retired.join(MANIFEST))?;
    for spare in [SPARE, SPARE_STAGING, SPARE_TAKEN] {
        match fs::rename(dir.join(spare), retired.join(spare)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(error)
                    .with_context(|| format!("retire the spare of {}", dir.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_retired(dir: &Path) -> bool {
    dir.to_str().is_some_and(|name| name.ends_with(RETIRED))
}

fn retired_name(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(RETIRED);
    PathBuf::from(name)
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).with_context(|| format!("rename {}", from.display()))
}

#[cfg(test)]
mod tests;
