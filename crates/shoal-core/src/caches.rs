//! Only caches whose tools lock or address entries by content are safe to share
//! between live workspaces.
#[cfg(test)]
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::WorktreeId;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use shoal_ids::cache_claim_ids::CacheClaimId;
use shoal_protocol::{
    cache_claims::{Claim, Directory},
    cleanup::CachePlan,
};
use std::os::unix::fs::MetadataExt;

use crate::{
    config::repo::{Cache, CacheAccess},
    model::Repository,
    shoal_dirs::{Contents, ShoalDir},
};

mod purge;

pub use purge::Purge;
use purge::directory_inode;

const SHARED: &str = "shared";
/// Apart from [`SHARED`]: a worktree whose config still shares a cache that
/// another's makes exclusive writes it without a claim.
const EXCLUSIVE: &str = "exclusive";
/// The kinds of cache that every worktree of the repository uses, which
/// emptying takes.
const COMMON: [&str; 2] = [SHARED, EXCLUSIVE];
/// Each worktree's copy caches, in a directory named by its ID.
const PRIVATE: &str = "private";
/// The empty directories work gets in place of busy exclusive caches, in a
/// directory named by its claim.
const TEMPORARY: &str = "temporary";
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
    /// `private`; without it, they are unavailable, as exclusive caches are
    /// to work that claimed none.
    pub fn locate(
        &self,
        caches: &BTreeMap<String, Cache>,
        private: Option<&Path>,
    ) -> CacheDirectories {
        let mut directories = CacheDirectories::default();
        for (name, cache) in caches {
            let directory = match cache.access {
                CacheAccess::Shared => Some(self.root().join(SHARED).join(name)),
                CacheAccess::Copy => private.map(|private| private.join(name)),
                CacheAccess::Wait | CacheAccess::None => None,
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

    /// The exclusive caches `names`, for work that holds each.
    pub fn held<'a>(
        &self,
        names: impl IntoIterator<Item = &'a String>,
    ) -> BTreeMap<String, PathBuf> {
        let exclusive = self.root().join(EXCLUSIVE);
        (names.into_iter())
            .map(|name| (name.clone(), exclusive.join(name)))
            .collect()
    }

    /// The exclusive caches of the work that holds `claim`.
    pub fn claimed(&self, claim: &Claim) -> BTreeMap<String, PathBuf> {
        let temporary = self.root().join(TEMPORARY).join(claim.id.as_str());
        let mut directories = BTreeMap::new();
        for (name, directory) in &claim.caches {
            match directory {
                Directory::Held => directories.extend(self.held([name])),
                Directory::Temporary => {
                    directories.insert(name.clone(), temporary.join(name));
                }
            }
        }
        directories
    }

    /// The worktrees that keep private copies here, none where Shoal did
    /// not create the caches directory for this repository.
    pub fn private_worktrees(&self) -> Result<Vec<WorktreeId>> {
        let names = self.names_in(PRIVATE)?;
        Ok(names.into_iter().map(WorktreeId::from).collect())
    }

    /// Delete the copy caches of `worktree`, once it is gone, where Shoal
    /// created the caches directory for this repository.
    pub fn remove_private(&self, worktree: &WorktreeId) -> Result<()> {
        self.remove_in(PRIVATE, worktree.as_str())
    }

    /// The claims that have temporary directories here.
    pub fn temporary_claims(&self) -> Result<Vec<CacheClaimId>> {
        let names = self.names_in(TEMPORARY)?;
        Ok(names.into_iter().map(CacheClaimId::from).collect())
    }

    /// Delete the temporary directories of `claim`, once its work is gone.
    pub fn remove_temporary(&self, claim: &CacheClaimId) -> Result<()> {
        self.remove_in(TEMPORARY, claim.as_str())
    }

    fn names_in(&self, kind: &str) -> Result<Vec<String>> {
        let directory = self.root().join(kind);
        if !self.dir.is_own() {
            return Ok(Vec::new());
        }
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", directory.display()));
            }
        };
        let mut names = Vec::new();
        for entry in entries {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    fn remove_in(&self, kind: &str, name: &str) -> Result<()> {
        let parent = self.root().join(kind);
        let directory = parent.join(name);
        if !self.dir.is_own() || directory.symlink_metadata().is_err() {
            return Ok(());
        }
        ensure!(
            fs::symlink_metadata(&parent).is_ok_and(|metadata| metadata.is_dir()),
            "{} is no directory of its own",
            parent.display()
        );
        crate::fsutil::subvolume::remove_tree(&crate::fsutil::subvolume::Btrfs, &directory, &[])
            .with_context(|| format!("remove {}", directory.display()))
    }

    /// The shared cache `name`. `None` unless Shoal created the caches
    /// directory for this repository and no symlink leads out of it on the
    /// way, so its entries may be deleted.
    pub fn owned(&self, name: &str) -> Option<PathBuf> {
        self.owned_in(SHARED, name)
    }

    fn owned_in(&self, kind: &str, name: &str) -> Option<PathBuf> {
        let parent = self.root().join(kind);
        let cache = parent.join(name);
        let real = |directory: &Path| {
            fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir())
        };
        (self.dir.is_own() && real(&parent) && real(&cache)).then_some(cache)
    }

    pub(crate) fn prepare(
        &self,
        caches: &BTreeMap<String, Cache>,
        private: Option<&Path>,
    ) -> Result<CacheDirectories> {
        self.create(self.locate(caches, private))
    }

    fn create(&self, directories: CacheDirectories) -> Result<CacheDirectories> {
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

    /// The names of the caches that emptying takes.
    pub fn list(&self) -> Result<Vec<String>> {
        let common = self.common()?;
        let names: BTreeSet<String> = common.into_iter().map(|(_, name)| name).collect();
        Ok(names.into_iter().collect())
    }

    /// The caches that emptying takes, each with its kind. It keeps those a
    /// preset fills only with its own files: processes started with an
    /// exported environment still name them.
    fn common(&self) -> Result<Vec<(&'static str, String)>> {
        let mut caches = Vec::new();
        for kind in COMMON {
            let directory = self.root().join(kind);
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("read {}", directory.display()));
                }
            };
            for entry in entries {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if !crate::presets::KEPT_CACHES.contains(&name.as_str()) {
                    caches.push((kind, name));
                }
            }
        }
        Ok(caches)
    }

    pub fn names(plan: &CachePlan) -> Vec<String> {
        let names: BTreeSet<&str> = (plan.inodes.keys())
            .map(|path| planned(path).map_or(path.as_str(), |(_, name)| name))
            .collect();
        names.into_iter().map(str::to_owned).collect()
    }

    pub fn plan(&self) -> Result<Option<CachePlan>> {
        let caches = self.common()?;
        let mut inodes = self.interrupted()?;
        if caches.is_empty() && inodes.is_empty() {
            return Ok(None);
        }
        self.dir.ensure_own()?;
        let device = self.root().metadata()?.dev();
        for (kind, name) in caches {
            let cache = self
                .owned_in(kind, &name)
                .with_context(|| format!("cannot verify ownership of cache {name}"))?;
            let metadata = cache.symlink_metadata()?;
            ensure!(
                metadata.dev() == device,
                "cache {name} is on another filesystem"
            );
            inodes.insert(format!("{kind}/{name}"), metadata.ino());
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
            "caches changed since preview. Preview cleanup again"
        );
        let mut purge = Purge {
            layout: self.clone(),
            device: plan.device,
            batches: BTreeMap::new(),
        };
        let mut caches = Vec::new();
        for (path, inode) in &plan.inodes {
            if planned(path).is_some() {
                caches.push(path.as_str());
            } else {
                purge.batches.insert(path.clone(), *inode);
            }
        }
        if !caches.is_empty() {
            purge.stage(caches)?;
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

/// The kind and name of the cache at `path` in a plan; none for an
/// interrupted batch.
fn planned(path: &str) -> Option<(&str, &str)> {
    path.split_once('/')
        .filter(|(kind, _)| COMMON.contains(kind))
}

/// The directories of a repository's caches, by name, for one place work
/// runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheDirectories {
    located: BTreeMap<String, PathBuf>,
    /// The copy caches of work without a worktree and the exclusive caches of
    /// work that claimed none, whose placeholders leave a variable unset.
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

    /// These with the directories `granted` for exclusive caches among the
    /// unavailable ones.
    pub fn with(mut self, granted: BTreeMap<String, PathBuf>) -> Self {
        for (name, directory) in granted {
            if let Some(index) = self.unavailable.iter().position(|other| *other == name) {
                self.unavailable.remove(index);
                self.located.insert(name, directory);
            }
        }
        self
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

/// As [`directories`] for work that holds `claim`.
pub fn claimed_directories(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
    worktree: Option<&WorktreeId>,
    claim: &Claim,
) -> Result<CacheDirectories> {
    let layout = Layout::of(repo);
    layout.create(locate(repo, caches, worktree).with(layout.claimed(claim)))
}

/// As [`directories`] for a build whose copy caches are in `private` and
/// that holds the exclusive caches `held`.
pub fn directories_in(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
    private: &Path,
    held: &[String],
) -> Result<CacheDirectories> {
    let layout = Layout::of(repo);
    layout.create(layout.locate(caches, Some(private)).with(layout.held(held)))
}

#[cfg(test)]
mod tests;
