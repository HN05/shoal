//! A directory outside repositories is marked with the state directory of the
//! daemon that keeps it, so a daemon sharing `root_dir` neither uses nor sweeps
//! another's.
use shoal_ids::repository_ids::RepositoryId;
use std::{
    fs::Permissions,
    io::{self, ErrorKind},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{
    fsutil::marked_dirs::{
        OWNER_MARKER, check_marked_dir, create_marked_dir, is_marked_dir, marked_owner,
    },
    model::Repository,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contents {
    TmpDirs,
    Attachments,
    Fetched,
    ProposalFiles,
    /// What the one-shot reviewers of an earlier release left: their
    /// checkouts and output, which the repository's removal deletes.
    ReviewRuns,
    GateRuns,
    Caches,
    ImportedSessions,
    Imports,
    Seed,
}

impl Contents {
    pub const ALL: [Self; 10] = [
        Self::TmpDirs,
        Self::Attachments,
        Self::Fetched,
        Self::ProposalFiles,
        Self::ReviewRuns,
        Self::GateRuns,
        Self::Caches,
        Self::ImportedSessions,
        Self::Imports,
        Self::Seed,
    ];

    pub fn directory(self) -> &'static str {
        match self {
            Self::TmpDirs => ".tmp",
            Self::Attachments => ".attachments",
            Self::Fetched => ".fetched",
            Self::ProposalFiles => ".proposals",
            Self::ReviewRuns => ".reviews",
            Self::GateRuns => ".gate",
            Self::Caches => ".caches",
            Self::ImportedSessions => ".sessions",
            Self::Imports => ".imports",
            Self::Seed => ".seed",
        }
    }

    fn may_hold_closed_dirs(self) -> bool {
        matches!(self, Self::TmpDirs | Self::ReviewRuns)
    }

    fn description(self) -> &'static str {
        match self {
            Self::TmpDirs => "temporary files",
            Self::Attachments => "attached files",
            Self::Fetched => "fetched files",
            Self::ProposalFiles => "proposals' files",
            Self::ReviewRuns => "review runs",
            Self::GateRuns => "gate runs",
            Self::Caches => "shared caches",
            Self::ImportedSessions => "imported session files",
            Self::Imports => "packages being imported",
            Self::Seed => "seed build",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShoalDir {
    root: PathBuf,
    owner: String,
    contents: Contents,
}

impl ShoalDir {
    pub fn new(workspaces_dir: &Path, repository_id: &RepositoryId, contents: Contents) -> Self {
        Self::marked(workspaces_dir, repository_id.to_string(), contents)
    }

    pub fn outside_repositories(root_dir: &Path, state: &Path, contents: Contents) -> Self {
        Self::marked(root_dir, state.display().to_string(), contents)
    }

    pub fn of(repo: &Repository, contents: Contents) -> Self {
        Self::new(&repo.workspaces_dir, &repo.id, contents)
    }

    fn marked(directory: &Path, owner: String, contents: Contents) -> Self {
        Self {
            root: directory.join(contents.directory()),
            owner,
            contents,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn create(&self) -> Result<()> {
        create_marked_dir(&self.root, &self.owner)
            .with_context(|| format!("create {}", self.root.display()))?;
        self.ensure_own()
    }

    pub fn ensure_own(&self) -> Result<()> {
        let shown = self.root.display();
        let holds = self.contents.description();
        if let Some(owner) = marked_owner(&self.root).filter(|owner| *owner != self.owner) {
            bail!(
                "{shown} holds the {holds} of {owner}, which this Shoal is not; give each Shoal \
                 its own root_dir"
            );
        }
        ensure!(
            self.is_own(),
            "{shown} is not a directory Shoal created for {holds}; move it away"
        );
        Ok(())
    }

    /// A real directory, so nothing created or deleted in it is reached through
    /// a symlink or belongs to anyone else.
    pub fn is_own(&self) -> bool {
        is_marked_dir(&self.root, &self.owner)
    }

    pub fn check_own(&self) -> io::Result<bool> {
        check_marked_dir(&self.root, &self.owner)
    }

    pub fn remove(&self) -> Result<()> {
        if !self.is_own() {
            return Ok(());
        }
        match self.contents.may_hold_closed_dirs() {
            true => remove_dir_opening(&self.root),
            false => remove_dir(&self.root),
        }
    }

    pub fn unmark(&self) -> Result<()> {
        remove_file(&self.root.join(OWNER_MARKER))?;
        remove_if_empty(&self.root)
    }
}

pub fn remove_dir(directory: &Path) -> Result<()> {
    deleted(directory, std::fs::remove_dir_all(directory))
}

pub fn remove_dir_opening(directory: &Path) -> Result<()> {
    deleted(directory, remove_opening(directory))
}

fn deleted(directory: &Path, result: io::Result<()>) -> Result<()> {
    match result {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("delete {}", directory.display()))
        }
        _ => Ok(()),
    }
}

fn remove_opening(directory: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(directory) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            open_to_owner(directory)?;
            std::fs::remove_dir_all(directory)
        }
        result => result,
    }
}

fn open_to_owner(directory: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(directory)?;
    if !metadata.is_dir() {
        return Ok(());
    }
    let mode = metadata.permissions().mode();
    if mode & 0o700 != 0o700 {
        std::fs::set_permissions(directory, Permissions::from_mode(mode | 0o700))?;
    }
    for entry in std::fs::read_dir(directory)? {
        open_to_owner(&entry?.path())?;
    }
    Ok(())
}

pub fn remove_file(file: &Path) -> Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("delete {}", file.display()))
        }
        _ => Ok(()),
    }
}

pub fn remove_if_empty(directory: &Path) -> Result<()> {
    match std::fs::remove_dir(directory) {
        Err(error)
            if !matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Err(error).with_context(|| format!("delete {}", directory.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
