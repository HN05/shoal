//! Removing a worktree for every space with access to it, as `shoal
//! worktree rm` asks, and the records that keep such worktrees for their
//! restore. See `docs/design/spaces.md#removing-a-worktree`.
pub(crate) mod records;
mod restore;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::removal::WorktreeGoes;

use crate::Spaces;
use crate::daemon::Daemon;

impl Spaces {
    /// Removes `worktree` for every space with access to it. A worktree a
    /// space's agent works in goes as that agent moves to the repository's
    /// checkout. Every space with access hears that its access ended except
    /// the worker, or `caller` when no space works there.
    pub async fn remove_worktree_for_all(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        caller: Option<&SpaceId>,
    ) -> Result<WorktreeGoes> {
        let state = self.store.state();
        let worker = shoal_store::spaces::working_in(&state, worktree).next();
        match worker.map(|worker| worker.id.clone()) {
            Some(worker) => self.remove_worked_worktree(daemon, &worker).await,
            None => {
                (self.remove_unworked_worktree(daemon, worktree, caller)).await?;
                Ok(WorktreeGoes::Now)
            }
        }
    }
}
