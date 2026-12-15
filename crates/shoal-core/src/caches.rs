//! Only caches whose tools lock or address entries by content are safe to share
//! between live workspaces.
#[cfg(test)]
use shoal_ids::repository_ids::RepositoryId;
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
    shoal_dirs::{Contents, ShoalDir, remove_dir},
};

const SHARED: &str = "shared";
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

    pub fn locate(&self, caches: &BTreeMap<String, Cache>) -> BTreeMap<String, PathBuf> {
        caches
            .keys()
            .map(|name| (name.clone(), self.root().join(SHARED).join(name)))
            .collect()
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
    ) -> Result<BTreeMap<String, PathBuf>> {
        if caches.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.dir.create()?;
        let directories = self.locate(caches);
        for (name, directory) in &directories {
            fs::create_dir_all(directory)
                .with_context(|| format!("create {}", directory.display()))?;
            crate::presets::prepare_cache(name, directory)?;
        }
        Ok(directories)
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

    pub fn plan(&self) -> Result<Option<CachePlan>> {
        let names = self.list()?;
        if names.is_empty() {
            return Ok(None);
        }
        self.dir.ensure_own()?;
        let path = self.root().join(SHARED);
        let device = self.root().metadata()?.dev();
        let mut inodes = BTreeMap::new();
        for name in names {
            let cache = self
                .owned(&name)
                .with_context(|| format!("cannot verify ownership of cache {name}"))?;
            let metadata = cache.symlink_metadata()?;
            ensure!(
                metadata.dev() == device,
                "cache {name} is on another filesystem"
            );
            inodes.insert(name, metadata.ino());
        }
        Ok(Some(CachePlan {
            path,
            device,
            inodes,
        }))
    }

    pub fn move_aside(&self, plan: &CachePlan) -> Result<()> {
        ensure!(
            self.plan()?.as_ref() == Some(plan),
            "shared caches changed since preview. Preview cleanup again"
        );
        let batch = self
            .root()
            .join(TRASH)
            .join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&batch)?;
        let shared = self.root().join(SHARED);
        for name in plan.inodes.keys() {
            let cache = shared.join(name);
            fs::rename(&cache, batch.join(name))
                .with_context(|| format!("move {} aside", cache.display()))?;
        }
        Ok(())
    }

    pub fn purge(&self) -> Result<()> {
        if !self.dir.is_own() {
            return Ok(());
        }
        remove_dir(&self.root().join(TRASH))
    }

    pub fn remove(&self) -> Result<()> {
        self.dir.remove()
    }
}

pub fn locate(repo: &Repository, caches: &BTreeMap<String, Cache>) -> BTreeMap<String, PathBuf> {
    Layout::of(repo).locate(caches)
}

pub fn directories(
    repo: &Repository,
    caches: &BTreeMap<String, Cache>,
) -> Result<BTreeMap<String, PathBuf>> {
    Layout::of(repo).prepare(caches)
}

#[cfg(test)]
mod tests;
