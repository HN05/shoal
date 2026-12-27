pub(crate) mod records;
mod restore;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::removal::WorktreeGoes;

use crate::Spaces;
use crate::daemon::Daemon;

impl Spaces {
    pub async fn remove_worktree_for_all(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        caller: Option<&SpaceId>,
    ) -> Result<WorktreeGoes> {
        let state = self.store.state();
        let worker = shoal_store::spaces::working_in(&state, worktree).next();
        match worker.map(|worker| worker.id.clone()) {
            Some(worker) => {
                // Before the conversion stops the space's agent.
                self.ensure_replica_unchanged(daemon, &worker, worktree)
                    .await?;
                self.remove_worked_worktree(daemon, &worker).await
            }
            None => {
                (self.remove_unworked_worktree(daemon, worktree, caller)).await?;
                Ok(WorktreeGoes::Now)
            }
        }
    }
}
