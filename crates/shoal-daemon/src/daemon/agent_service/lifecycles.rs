//! The lifecycles of workspaces, which an execution waits out and holds.
use crate::daemon::Manager;
use crate::model::Workspace;
use crate::state::WorkspaceState;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Lifecycles;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::lifecycle::{Generation, Reservation};

impl Lifecycles for Manager {
    fn fail_preparation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        error: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.fail_preparation(worktree, error))
    }

    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>> {
        Box::pin(self.spaces.reserve_lifecycle(id, state))
    }

    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.spaces.release_lifecycle(reservation, error))
    }

    fn reserved_since<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        seen: Option<Generation>,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.reserved_since(worktree, seen))
    }

    fn lifecycle_generation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(self.spaces.lifecycle_generation(worktree))
    }

    fn check_lifecycle<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.check_lifecycle(id))
    }

    fn await_reservation_end<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        wanted: &'a (dyn Fn() -> Result<()> + Send + Sync),
    ) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(self.spaces.await_reservation_end(worktree, wanted))
    }

    fn ensure_no_pending_rename<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.ensure_no_pending_rename(id))
    }

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.verify_worktree(self, workspace))
    }
}
