//! Workspaces that own their worktrees.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_protocol::state::WorkspaceState;
use shoal_store::lifecycle::Reservation;

use crate::daemon::Worktrees;

/// Every workspace's worktree is verifiably its own.
pub(super) struct Owned;

impl Worktrees for Owned {
    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>> {
        Absent.reserve_lifecycle(id, state)
    }

    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>> {
        Absent.release_lifecycle(reservation, error)
    }

    fn ensure_movable_workspace<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn record_moved_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Absent.record_moved_worktree(workspace)
    }
}
