use super::{RepositoryId, Spaces, git};
use crate::model::Repository;
use anyhow::Result;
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
    pub(super) async fn prune(
        &self,
        repo: &Repository,
        changed: bool,
        interrupt: impl Future<Output = ()>,
    ) -> Result<()> {
        if !self.pending_prunes.requested(&repo.id, changed) {
            return Ok(());
        }
        // Moves take fetch before Git. Never wait for fetch while holding Git.
        let Some(_fetch) = self.gates.try_lock_fetch(&repo.id) else {
            return Ok(());
        };
        if git::checkpoint::prune_unreachable(&repo.path, interrupt).await? {
            self.pending_prunes.finished(&repo.id);
        }
        Ok(())
    }
}
