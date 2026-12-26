//! Only caches whose tools lock or address entries by content are safe to share
//! between live workspaces.
#[cfg(test)]
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::WorktreeId;
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use shoal_protocol::cleanup::CachePlan;
use std::os::unix::fs::MetadataExt;

use crate::{
    config::repo::Cache,
    model::Repository,
    shoal_dirs::{Contents, ShoalDir},
};

mod purge;

pub use purge::Purge;
use purge::directory_inode;

const SHARED: &str = "shared";
/// Each worktree's copy caches, in a directory named by its ID.
const PRIVATE: &str = "private";
/// The shared cache that holds the entries jobs save with `actions/cache`.
/// Its dot keeps a configured cache from taking its name.
pub const ACTIONS_CACHE: &str = "runner.actions";
/// Where emptied caches wait for deletion, inside `.caches` so moving one
/// there never crosses filesystems.
const TRASH: &str = "trash";

#[derive(Debug, Clone)]
pub struct Layout {
    dir: ShoalDir,
}

impl Layout {
    #[cfg(test)]
    pub(crate) fn new(workspaces_dir: &Path, repository_id: &RepositoryId) -> Self {
        Self {
            dir: ShoalDir::new(workspaces_dir, repository_id, Contents::Caches),
        }
    }

    pub fn of(repo: &Repository) -> Self {
        Self {
            dir: ShoalDir::of(repo, Contents::Caches),
        }
    }

    pub fn root(&self) -> &Path {
        self.dir.root()
    }

    /// Where each of `caches` is for work whose copy caches are in
    /// `private`; without it, they are unavailable.
    pub fn locate(
        &self,
        caches: &BTreeMap<String, Cache>,
        private: Option<&Path>,
    ) -> CacheDirectories {
        let mut directories = CacheDirectories::default();
        for (name, cache) in caches {
            let directory = match (cache.is_copy(), private) {
                (false, _) => Some(self.root().join(SHARED).join(name)),
                (true, private) => private.map(|private| private.join(name)),
            };
            match directory {
                Some(directory) => {
                    directories.located.insert(name.clone(), directory);
                }
                None => directories.unavailable.push(name.clone()),
            }
        }
        directories
    }

    /// The directory of the copy caches of the worktree `worktree`.
    pub fn private(&self, worktree: &WorktreeId) -> PathBuf {
        self.root().join(PRIVATE).join(worktree.as_str())
    }

    /// The worktrees that keep private copies here, none where Shoal did
    /// not create the caches directory for this repository.
    pub fn private_worktrees(&self) -> Result<Vec<WorktreeId>> {
        let private = self.root().join(PRIVATE);
        if !self.dir.is_own() {
            return Ok(Vec::new());
        }
        let entries = match fs::read_dir(&private) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error).with_context(|| format!("read {}", private.display())),
        };
        let mut worktrees = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            worktrees.push(WorktreeId::from(name.to_string_lossy().into_owned()));
        }
        worktrees.sort();
        Ok(worktrees)
    }

    /// Delete the copy caches of `worktree`, once it is gone, where Shoal
    /// created the caches directory for this repository.
    pub fn remove_private(&self, worktree: &WorktreeId) -> Result<()> {
        let private = self.private(worktree);
        if !self.dir.is_own() || private.symlink_metadata().is_err() {
            return Ok(());
        }
        ensure!(
            fs::symlink_metadata(self.root().join(PRIVATE)).is_ok_and(|metadata| metadata.is_dir()),
            "{} is no directory of its own",
            self.root().join(PRIVATE).display()
        );
        crate::fsutil::subvolume::remove_tree(&crate::fsutil::subvolume::Btrfs, &private, &[])
            .with_context(|| format!("remove {}", private.display()))
    }

    /// `None` unless Shoal created the caches directory for this repository and
    /// no symlink leads out of it on the way, so its entries may be deleted.
    pub fn owned(&self, name: &str) -> Option<PathBuf> {
        let shared = self.root().join(SHARED);
        let cache = shared.join(name);
        let real = |directory: &Path| {
            fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir())
        };
        (self.dir.is_own() && real(&shared) && real(&cache)).then_some(cache)
    }

    pub(crate) fn prepare(
        &self,
        caches: &BTreeMap<String, Cache>,
        private: Option<&Path>,
    ) -> Result<CacheDirectories> {
        let directories = self.locate(caches, private);
        if directories.located.is_empty() {
            return Ok(directories);
        }
        self.dir.create()?;
        for (name, directory) in &directories.located {
            fs::create_dir_all(directory)
                .with_context(|| format!("create {}", directory.display()))?;
            crate::presets::prepare_cache(name, directory)?;
        }
        Ok(directories)
    }

    /// The directory of the repository's `actions/cache` entries, created
    /// with the caches directory Shoal marks for the repository.
    pub fn actions(&self) -> Result<PathBuf> {
        self.dir.create()?;
        let directory = self.root().join(SHARED).join(ACTIONS_CACHE);
        fs::create_dir_all(&directory)
            .with_context(|| format!("create {}", directory.display()))?;
        self.owned(ACTIONS_CACHE)
            .with_context(|| format!("{} is no directory of its own", directory.display()))
    }

    /// Emptying keeps the caches a preset fills only with its own files:
    /// processes started with an exported environment still name them.
    pub fn list(&self) -> Result<Vec<String>> {
        let shared = self.root().join(SHARED);
        let entries = match fs::read_dir(&shared) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error).with_context(|| format!("read {}", shared.display())),
        };
        let mut names = entries
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()?;
        names.retain(|name| !crate::presets::KEPT_CACHES.contains(&name.as_str()));
        names.sort();
        Ok(names)
    }

    pub fn names(plan: &CachePlan) -> Vec<String> {
        plan.inodes
            .keys()
            .map(|path| path.strip_prefix("shared/").unwrap_or(path).to_owned())
            .collect()
    }

    pub fn plan(&self) -> Result<Option<CachePlan>> {
        let names = self.list()?;
        let mut inodes = self.interrupted()?;
        if names.is_empty() && inodes.is_empty() {
            return Ok(None);
        }
        self.dir.ensure_own()?;
        let device = self.root().metadata()?.dev();
        for name in names {
            let cache = self
                .owned(&name)
                .with_context(|| format!("cannot verify ownership of cache {name}"))?;
            let metadata = cache.symlink_metadata()?;
            ensure!(
                metadata.dev() == device,
                "cache {name} is on another filesystem"
            );
            inodes.insert(format!("{SHARED}/{name}"), metadata.ino());
        }
        Ok(Some(CachePlan {
            path: self.root().to_owned(),
            device,
            inodes,
        }))
    }

    fn interrupted(&self) -> Result<BTreeMap<String, u64>> {
        let trash = self.root().join(TRASH);
        if !trash.try_exists()? {
            return Ok(BTreeMap::new());
        }
        self.dir.ensure_own()?;
        let device = self.root().metadata()?.dev();
        directory_inode(&trash, device)?;
        let mut batches = BTreeMap::new();
        for entry in trash.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().context("invalid cache batch name")?;
            uuid::Uuid::parse_str(name).context("unrecognized cache batch")?;
            batches.insert(
                format!("{TRASH}/{name}"),
                directory_inode(&entry.path(), device)?,
            );
        }
        Ok(batches)
    }

    pub fn move_aside(&self, plan: &CachePlan) -> Result<Purge> {
        ensure!(
            self.plan()?.as_ref() == Some(plan),
            "shared caches changed since preview. Preview cleanup again"
        );
        let mut purge = Purge {
            layout: self.clone(),
            device: plan.device,
            batches: BTreeMap::new(),
        };
        let mut shared = Vec::new();
        for (path, inode) in &plan.inodes {
            if let Some(name) = path.strip_prefix("shared/") {
                shared.push(name);
            } else {
                purge.batches.insert(path.clone(), *inode);
            }
        }
        if !shared.is_empty() {
            purge.stage(shared)?;
        }
        Ok(purge)
    }

    pub fn purge(&self) -> Result<()> {
        if !self.dir.is_own() {
            return Ok(());
        }
        Purge {
            layout: self.clone(),
            device: self.root().metadata()?.dev(),
            batches: self.interrupted()?,
        }
        .remove()
    }

    pub fn remove(&self) -> Result<()> {
        self.dir.remove()
    }
}

/// The directories of a repository's caches, by name, for one place work
/// runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheDirectories {
    located: BTreeMap<String, PathBuf>,
    /// The copy caches of work without a worktree, whose placeholders leave
    /// a variable unset.
    unavailable: Vec<String>,
}

impl CacheDirectories {
    #[cfg(test)]
    pub(crate) fn new(located: BTreeMap<String, PathBuf>, unavailable: Vec<String>) -> Self {
        Self {
            located,
            unavailable,
        }
    }

    pub fn located(&self) -> &BTreeMap<String, PathBuf> {
        &self.located
    }

    pub fn unavailable(&self) -> &[String] {
        &self.unavailable
    }

    pub fn get(&self, name: &str) -> Option<&PathBuf> {
        self.located.get(name)
    }

    pub fn into_values(self) -> impl Iterator<Item = PathBuf> {
        self.located.into_values()
    }
}

impl std::ops::Index<&str> for CacheDirectories {
    type Output = PathBuf;

    fn index(&self, name: &str) -> &PathBuf {
        &self.located[name]
    }
}

/// Where `repo`'s `caches` are for work in the worktree `worktree`, or in
/// none.
pub fn locate(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
    worktree: Option<&WorktreeId>,
) -> CacheDirectories {
    let layout = Layout::of(repo);
    let private = worktree.map(|worktree| layout.private(worktree));
    layout.locate(caches, private.as_deref())
}

/// As [`locate`], creating the directories.
pub fn directories(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
    worktree: Option<&WorktreeId>,
) -> Result<CacheDirectories> {
    let layout = Layout::of(repo);
    let private = worktree.map(|worktree| layout.private(worktree));
    layout.prepare(caches, private.as_deref())
}

/// As [`directories`] for a build whose copy caches are in `private`.
pub fn directories_in(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
    private: &Path,
) -> Result<CacheDirectories> {
    Layout::of(repo).prepare(caches, Some(private))
}

#[cfg(test)]
mod tests;
