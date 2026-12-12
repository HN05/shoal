//! Emptying a repository's shared tool caches, which only happens while
//! nothing Shoal started can be using them.
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;

use shoal_core::caches::Layout;
use shoal_protocol::{cleanup::Emptying, model::Repository};

use crate::Repositories;

impl Repositories {
    /// Empty the repository's shared caches unless a tracked execution in one
    /// of its workspaces or its seed build is running; `None` when it has none.
    pub async fn empty_caches(&self, repo: &Repository, dry_run: bool) -> Result<Option<Emptying>> {
        let layout = Layout::of(repo);
        if !dry_run {
            // An interrupted pass may have left emptied caches behind.
            let purging = layout.clone();
            tokio::task::spawn_blocking(move || purging.purge()).await??;
        }
        let caches = layout.list()?;
        if caches.is_empty() {
            return Ok(None);
        }
        let Some(_seed) = self.pause_idle_seed(&repo.id) else {
            return Ok(Some(Emptying::Busy { caches }));
        };
        let (repository_id, moving) = (repo.id.clone(), layout.clone());
        let moved = self
            .store
            .write(move |tx| move_unless_running(&tx.state(), &repository_id, &moving, dry_run))
            .await?;
        let Some(caches) = moved else {
            return Ok(Some(Emptying::Busy {
                caches: layout.list()?,
            }));
        };
        if !dry_run {
            tokio::task::spawn_blocking(move || layout.purge()).await??;
        }
        Ok(Some(Emptying::Emptied { caches }))
    }
}

/// Move the repository's caches aside, or with `dry_run` list them, unless
/// one of its tracked executions is running; `None` when one is. Registering
/// an execution prepares the caches under the same write lock, so none can
/// start in between.
fn move_unless_running(
    state: &State,
    repository_id: &RepositoryId,
    layout: &Layout,
    dry_run: bool,
) -> Result<Option<Vec<String>>> {
    if crate::contents::repository_has_executions(state, repository_id) {
        return Ok(None);
    }
    let caches = if dry_run {
        layout.list()?
    } else {
        layout.move_aside()?
    };
    Ok(Some(caches))
}
