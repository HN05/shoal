use super::{RepositoryId, Spaces, git};
use crate::model::Repository;
use anyhow::Result;
use shoal_daemon_base::gates::Gate;
use std::{
    collections::HashSet,
    sync::{Mutex, MutexGuard, PoisonError},
};

#[derive(Default)]
pub(crate) struct PendingPrunes(Mutex<HashSet<RepositoryId>>);

impl PendingPrunes {
    fn lock(&self) -> MutexGuard<'_, HashSet<RepositoryId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn requested(&self, id: &RepositoryId, changed: bool) -> bool {
        let mut pending = self.lock();
        if changed {
            pending.insert(id.clone());
        }
        pending.contains(id)
    }

    fn finished(&self, id: &RepositoryId) {
        self.lock().remove(id);
    }
}

impl Spaces {
    pub(super) async fn prune(&self, repo: &Repository, changed: bool, path: Gate) -> Result<()> {
        if !self.pending_prunes.requested(&repo.id, changed) {
            return Ok(());
        }
        if let Some(scan) = git::checkpoint::prune::scan(&repo.path).await? {
            self.finish_prune(&repo.id, path, scan).await?;
        }
        self.pending_prunes.finished(&repo.id);
        Ok(())
    }

    async fn finish_prune(
        &self,
        id: &RepositoryId,
        path: Gate,
        scan: git::checkpoint::prune::Scan,
    ) -> Result<()> {
        let fetch = self.gates.lock_fetch(id).await;
        let git = self.gates.lock_git(id).await;
        let refs = self.gates.lock_checkpoints().await;
        let deletion = scan.recheck().await?;
        let guards = (refs, git, fetch, path);
        let (result, _guards) =
            tokio::task::spawn_blocking(move || (deletion.apply(), guards)).await?;
        result
    }
}
