use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::{
    model::Repository,
    shoal_dirs::{Contents, ShoalDir, remove_dir_opening},
};

#[derive(Debug, Clone)]
pub struct Layout {
    dir: ShoalDir,
}

impl Layout {
    pub fn new(workspaces_dir: &Path, repository_id: &RepositoryId) -> Self {
        Self {
            dir: ShoalDir::new(workspaces_dir, repository_id, Contents::TmpDirs),
        }
    }

    pub fn outside_repositories(root_dir: &Path, state: &Path) -> Self {
        Self {
            dir: ShoalDir::outside_repositories(root_dir, state, Contents::TmpDirs),
        }
    }

    pub fn of(repo: &Repository) -> Self {
        Self {
            dir: ShoalDir::of(repo, Contents::TmpDirs),
        }
    }

    pub fn root(&self) -> &Path {
        self.dir.root()
    }

    pub fn own_root(&self) -> Option<&Path> {
        self.dir.is_own().then(|| self.dir.root())
    }

    pub fn locate(&self, id: &SpaceId) -> PathBuf {
        self.root().join(id)
    }

    pub fn prepare(&self, id: &SpaceId) -> Result<PathBuf> {
        self.dir.create()?;
        let directory = self.locate(id);
        match fs::DirBuilder::new().mode(0o700).create(&directory) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                return Err(error).with_context(|| format!("create {}", directory.display()));
            }
            _ => {}
        }
        ensure!(
            fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir()),
            "{} is not a directory",
            directory.display()
        );
        Ok(directory)
    }

    /// What works in the directory counts as the space's, so a link put in its
    /// place must not lead elsewhere.
    pub fn existing(&self, id: &SpaceId) -> Option<PathBuf> {
        let directory = self.locate(id);
        (self.dir.is_own()
            && fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir()))
        .then_some(directory)
    }

    pub fn list(&self) -> Result<Vec<String>> {
        if !self.dir.is_own() {
            return Ok(Vec::new());
        }
        let entries =
            fs::read_dir(self.root()).with_context(|| format!("read {}", self.root().display()))?;
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                ids.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn remove_one(&self, id: &SpaceId) -> Result<()> {
        if !self.dir.is_own() {
            return Ok(());
        }
        remove_dir_opening(&self.locate(id))
    }

    pub fn remove(&self) -> Result<()> {
        self.dir.remove()
    }
}

pub fn locate(repo: &Repository, id: &SpaceId) -> PathBuf {
    Layout::of(repo).locate(id)
}

pub fn directory(repo: &Repository, id: &SpaceId) -> Result<PathBuf> {
    Layout::of(repo).prepare(id)
}

#[cfg(test)]
mod tests;
