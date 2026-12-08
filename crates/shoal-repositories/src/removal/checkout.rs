//! The checkout a removal deletes: a plain repository whose linked worktrees
//! are Shoal's, or worktrees outside Shoal that the removal deletes too.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use shoal_core::git::{
    self,
    worktree::{BranchRemoval, FileRemoval},
};
use shoal_daemon_base::ownership::paths::{is_real_directory, matches_recorded_worktree_path};
use shoal_protocol::model::{Repository, Workspace};

/// What a removal does with the checkout's linked worktrees outside Shoal,
/// such as those an agent tool made on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignWorktrees {
    /// Refuse the removal, naming every one.
    Refuse,
    /// Delete them with the checkout, whatever they hold.
    Delete,
}

/// The worktrees outside Shoal that a removal deletes.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Deletion(Vec<PathBuf>);

impl ForeignWorktrees {
    /// Delete them when the request forces it, else refuse them.
    pub fn forced(force: bool) -> Self {
        match force {
            true => Self::Delete,
            false => Self::Refuse,
        }
    }

    /// Why a removal of `repo` refuses `found`, its checkout's worktrees
    /// outside Shoal; none when it goes ahead.
    pub fn refusal(self, repo: &Repository, found: &[PathBuf]) -> Option<String> {
        let refused = self.plan(repo, found.to_vec()).err()?;
        Some(format!("{refused:#}"))
    }

    /// The deletion of `found`, the worktrees outside Shoal of the checkout
    /// of `repo`, or the refusal that names them all. One that holds the
    /// checkout or the repository's directory is refused either way: the
    /// removal deletes those on its own terms.
    pub(super) fn plan(self, repo: &Repository, found: Vec<PathBuf>) -> Result<Deletion> {
        if found.is_empty() {
            return Ok(Deletion(found));
        }
        if self == Self::Refuse {
            bail!(
                "repository has worktrees outside Shoal:\n{}\nremove them first, or retry shoal repo rm --force to delete them with it",
                listed(&found)
            );
        }
        for path in &found {
            ensure!(
                !repo.path.starts_with(path) && !repo.workspaces_dir.starts_with(path),
                "the worktree outside Shoal at {} holds the repository; refusing deletion",
                path.display()
            );
        }
        Ok(Deletion(found))
    }
}

fn listed(paths: &[PathBuf]) -> String {
    let lines: Vec<String> = (paths.iter())
        .map(|path| format!("  {}", path.display()))
        .collect();
    lines.join("\n")
}

impl Deletion {
    pub(super) fn paths(&self) -> &[PathBuf] {
        &self.0
    }

    /// Delete each worktree of `checkout` with its changes, locked or not.
    /// Its branch stays for the checkout's own deletion.
    pub(super) async fn run(self, checkout: &Path) -> Result<()> {
        for path in self.0 {
            let (files, branch) = (FileRemoval::ForceLocked, BranchRemoval::Keep);
            git::worktree::remove(checkout, &path, files, branch).await?;
        }
        Ok(())
    }
}

/// Refuse a checkout that is not a plain repository at its own root, with
/// its own Git directory.
pub(super) async fn check_plain(repo: &Repository) -> Result<()> {
    if let Some(problem) = shoal_core::repository::bare_flag_problem(&repo.path).await? {
        bail!("{problem}, then retry shoal repo rm --yes");
    }
    let root = git::worktree_root(&repo.path).await?;
    ensure!(
        root == repo.path,
        "repository path no longer points to its checkout root"
    );
    let git_dir = repo.path.join(".git");
    ensure!(
        is_real_directory(&git_dir)?,
        "repository Git directory is missing"
    );
    ensure!(
        git::common_dir(&repo.path).await? == git_dir,
        "repository uses external Git metadata; refusing deletion"
    );
    Ok(())
}

/// The linked worktrees of the checkout of `repo` that are neither one of
/// `workspaces` nor its seed's.
pub(super) async fn worktrees_outside_shoal(
    repo: &Repository,
    workspaces: &[Workspace],
) -> Result<Vec<PathBuf>> {
    let mut outside = Vec::new();
    for tree in git::listed_worktrees(&repo.path, git::run).await? {
        // Removing a directory outside Git leaves its registration behind.
        // Only ignore missing entries Git itself considers prunable; locked
        // worktrees may merely be on an unmounted disk. No global prune is needed
        // because successful repository deletion removes this metadata too.
        if tree.prunable && !tree.locked {
            match std::fs::symlink_metadata(&tree.path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error).context("inspect linked worktree"),
                Ok(_) => {}
            }
        }
        let mut owned = false;
        for workspace in workspaces {
            if matches_recorded_worktree_path(&workspace.path, &tree.path)? {
                owned = true;
                break;
            }
        }
        let seed = crate::seed::Layout::of(repo).is_worktree(&tree.path);
        if !(tree.path == repo.path || owned || seed) {
            outside.push(tree.path);
        }
    }
    Ok(outside)
}

#[cfg(test)]
mod tests;
