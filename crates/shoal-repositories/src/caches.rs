use anyhow::Result;
use shoal_core::{caches::Layout, fsutil::off_runtime};
use shoal_protocol::{
    cleanup::{CachePlan, Emptying},
    model::Repository,
};

use crate::{Repositories, contents::repository_has_executions};

impl Repositories {
    pub async fn empty_caches(&self, repo: &Repository, dry_run: bool) -> Result<Option<Emptying>> {
        let layout = Layout::of(repo);
        if !dry_run {
            purge(layout.clone()).await?;
        }
        let Some(plan) = off_runtime::run(move || layout.plan()).await? else {
            return Ok(None);
        };
        self.clean_caches(repo, plan, dry_run).await.map(Some)
    }

    pub async fn clean_caches(
        &self,
        repo: &Repository,
        plan: CachePlan,
        dry_run: bool,
    ) -> Result<Emptying> {
        let caches = Layout::names(&plan);
        let Some(_seed) = self.pause_idle_seed(&repo.id) else {
            return Ok(Emptying::Busy { caches });
        };
        let idle = if dry_run {
            !repository_has_executions(&self.store.state(), &repo.id)
        } else {
            self.move_idle_caches(repo, plan).await?
        };
        Ok(if idle {
            Emptying::Emptied { caches }
        } else {
            Emptying::Busy { caches }
        })
    }

    async fn move_idle_caches(&self, repo: &Repository, plan: CachePlan) -> Result<bool> {
        let id = repo.id.clone();
        let layout = Layout::of(repo);
        // Execution registration prepares its caches under the same writer.
        let moved = self
            .store
            .write(move |tx| {
                if repository_has_executions(&tx.state(), &id) {
                    return Ok(None);
                }
                layout.move_aside(&plan).map(Some)
            })
            .await?;
        let Some(purge) = moved else { return Ok(false) };
        tokio::task::spawn_blocking(move || purge.remove()).await??;
        Ok(true)
    }
}

async fn purge(layout: Layout) -> Result<()> {
    tokio::task::spawn_blocking(move || layout.purge()).await?
}
