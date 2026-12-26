use std::fs;

use anyhow::{Result, ensure};
use shoal_core::fsutil::off_runtime;
use shoal_git as git;
use shoal_protocol::model::Repository;
use shoal_refs::CommitId;

use super::{Layout, SeedDir};
use crate::{Repositories, daemon::Daemon};

impl Repositories {
    /// Removes every seed of the repository. The caller holds a [`SeedStop`]
    /// and the repository's Git gate.
    pub(crate) async fn remove_seed(&self, daemon: &dyn Daemon, repo: &Repository) -> Result<()> {
        let seeds = SeedDir::of(repo);
        let listed = seeds.clone();
        for layout in off_runtime::run(move || listed.layouts()).await? {
            self.remove_seed_worktree(daemon, repo, &layout).await?;
        }
        tokio::task::spawn_blocking(move || seeds.remove_owned()).await?
    }

    /// Removes one seed. The caller stops it and holds the repository's Git
    /// gate.
    pub(crate) async fn remove_seed_layout(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
    ) -> Result<()> {
        self.remove_seed_worktree(daemon, repo, layout).await?;
        let layout = layout.clone();
        tokio::task::spawn_blocking(move || layout.remove_owned()).await?
    }

    async fn remove_seed_worktree(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        layout: &Layout,
    ) -> Result<()> {
        self.remove_seed_container(daemon, repo, layout).await;
        let worktree = layout.worktree();
        if worktree.symlink_metadata().is_ok() {
            ensure_seed_worktree(repo, layout).await?;
            let outputs = layout.clone();
            off_runtime::run(move || {
                outputs.destroy_worktree_outputs();
                Ok(())
            })
            .await?;
            git::seed::remove_worktree(&repo.path, &worktree).await?;
        }
        Ok(())
    }
}

pub(super) async fn check_out_seed(
    repo: &Repository,
    layout: &Layout,
    tip: &CommitId,
) -> Result<()> {
    layout.claim()?;
    let worktree = layout.worktree();
    if worktree.symlink_metadata().is_ok() {
        ensure_seed_worktree(repo, layout).await?;
        return git::seed::check_out(&worktree, tip.as_str()).await;
    }
    git::seed::add_worktree(&repo.path, &worktree, tip.as_str(), &layout.lock_reason()).await?;
    shoal_daemon_base::ownership::mark_owner(
        &git::git_dir(&worktree).await?,
        &layout.worktree_owner(),
    )
}

async fn ensure_seed_worktree(repo: &Repository, layout: &Layout) -> Result<()> {
    ensure!(
        is_seed_worktree(repo, layout).await?,
        "{} is not the seed worktree Shoal created; move it away to rebuild or remove the seed",
        layout.worktree().display()
    );
    Ok(())
}

/// Git keeps the admin directory's seed marker across moves and drops it
/// when the worktree is re-created.
pub async fn is_seed_worktree(repo: &Repository, layout: &Layout) -> Result<bool> {
    let worktree = layout.worktree();
    let real = fs::symlink_metadata(&worktree).is_ok_and(|metadata| metadata.is_dir());
    if !real || layout.ensure_owned().is_err() {
        return Ok(false);
    }
    let Ok(dirs) = git::checkout_dirs(&worktree).await else {
        return Ok(false);
    };
    if fs::canonicalize(&worktree).ok().as_ref() != Some(&dirs.root)
        || dirs.common_dir != git::common_dir(&repo.path).await?
    {
        return Ok(false);
    }
    let owner = shoal_daemon_base::ownership::marked_owner(&dirs.git_dir)?;
    Ok(owner == Some(layout.worktree_owner()))
}
