use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_core::shoal_dirs::{Contents, ShoalDir};
use shoal_daemon_base::log;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Repository;

use crate::Repositories;

impl Repositories {
    /// Delete every repository's `.reviews` directory, with the checkouts
    /// of the runs an upgrade interrupted.
    pub async fn delete_earlier_review_runs(&self) {
        for repo in self.list() {
            let shown = repo.workspaces_dir.display().to_string();
            if let Err(error) = delete_review_runs_of(repo).await {
                log!("{shown}/.reviews not deleted: {error:#}");
            }
        }
    }
}

async fn delete_review_runs_of(repo: Repository) -> Result<()> {
    let planned =
        tokio::task::spawn_blocking(move || EarlierReviewRuns::of(&repo.workspaces_dir, &repo.id))
            .await??;
    match planned {
        Some(runs) => runs.delete().await,
        None => Ok(()),
    }
}

struct EarlierReviewRuns {
    dir: ShoalDir,
    checkouts: Vec<PathBuf>,
}

impl EarlierReviewRuns {
    /// None unless Shoal created the repository's `.reviews` directory.
    fn of(workspaces_dir: &Path, id: &RepositoryId) -> Result<Option<Self>> {
        let dir = ShoalDir::new(workspaces_dir, id, Contents::ReviewRuns);
        if !dir.check_own()? {
            return Ok(None);
        }
        let mut checkouts = Vec::new();
        for entry in std::fs::read_dir(dir.root())? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                checkouts.push(entry.path().join("checkout"));
            }
        }
        Ok(Some(Self { dir, checkouts }))
    }

    async fn delete(self) -> Result<()> {
        for checkout in &self.checkouts {
            shoal_git::detached::remove(checkout).await?;
        }
        tokio::task::spawn_blocking(move || self.dir.remove()).await?
    }
}

#[cfg(test)]
mod tests;
