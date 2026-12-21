//! Git worktrees under a repository's Shoal directory that no workspace
//! owns, which the user may adopt.
use crate::Spaces;
use crate::daemon::Daemon;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{git, log, model::UntrackedWorktree};

pub struct OwnedWorktrees {
    pub tracked: HashSet<PathBuf>,
    /// None unless the seed's worktree verifies as Shoal's.
    pub seed: Option<PathBuf>,
}

impl OwnedWorktrees {
    /// Leaves out the checkout and Shoal's seed.
    pub fn untracked<'a>(
        &self,
        checkout: &Path,
        root: &Path,
        trees: &'a [git::Worktree],
    ) -> impl Iterator<Item = &'a Path> {
        trees
            .iter()
            .filter(move |tree| {
                tree.path.starts_with(root)
                    && tree.path != checkout
                    && !(self.seed.as_ref()).is_some_and(|seed| is_path(seed, &tree.path))
                    && !self.tracked.contains(&tree.path)
            })
            .map(|tree| tree.path.as_path())
    }
}

impl Spaces {
    /// Leaves out a repository whose Git gate is busy, since its ownership
    /// is changing.
    pub async fn untracked_worktrees(&self, daemon: &dyn Daemon) -> Result<Vec<UntrackedWorktree>> {
        let mut untracked = Vec::new();
        for repo in daemon.repositories().all().await? {
            let Some(_guard) = self.gates.try_lock_git(&repo.id) else {
                continue;
            };
            let root = &repo.workspaces_dir;
            let owned = self.owned_worktrees(daemon, &repo, root).await?;
            let trees = match git::worktrees(&repo.path, git::run).await {
                Ok(trees) => trees,
                Err(error) => {
                    log!(
                        "untracked worktrees of {} not listed: {error:#}",
                        repo.path.display()
                    );
                    continue;
                }
            };
            untracked.extend(owned.untracked(&repo.path, root, &trees).map(|path| {
                UntrackedWorktree {
                    repository_id: repo.id.clone(),
                    path: path.to_owned(),
                }
            }));
        }
        Ok(untracked)
    }

    /// The caller holds the repository's Git gate so ownership stays
    /// current.
    pub async fn owned_worktrees(
        &self,
        daemon: &dyn Daemon,
        repo: &crate::model::Repository,
        root: &Path,
    ) -> Result<OwnedWorktrees> {
        let tracked = self
            .list_workspaces()
            .await?
            .into_iter()
            .map(|w| w.repository.worktree.path)
            .collect();
        let seed = daemon.seeds().verified_seed_worktree(repo, root).await;
        Ok(OwnedWorktrees { tracked, seed })
    }
}

/// Compares as Git lists the worktree and after resolving links.
fn is_path(worktree: &Path, path: &Path) -> bool {
    path == worktree || std::fs::canonicalize(worktree).is_ok_and(|real| real == path)
}

#[cfg(test)]
mod tests;
