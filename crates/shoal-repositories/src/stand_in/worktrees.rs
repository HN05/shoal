use std::sync::{Arc, Mutex};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_protocol::state::WorkspaceState;
use shoal_store::{Store, lifecycle::Reservation, test_support::lifecycles};

use crate::daemon::Worktrees;

/// What a test does as the next reservation of a workspace begins.
pub(crate) type OnReserve = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Reserves the workspaces a test records, in the service's store.
pub(super) struct Reserved {
    pub(super) store: Store,
    pub(super) on_reserve: OnReserve,
}

impl Worktrees for Reserved {
    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>> {
        if let Some(act) = self.on_reserve.lock().unwrap().take() {
            act();
        }
        let id = id.to_owned();
        Box::pin((self.store).write(move |tx| lifecycles::reserve(tx, &id, state)))
    }

    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>> {
        let releasing = move |tx: &shoal_store::Write<'_>| {
            lifecycles::release(tx, reservation, error.as_deref())
        };
        Box::pin(self.store.write(releasing))
    }

    fn ensure_movable_workspace<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.ensure_movable_workspace(workspace)
    }

    fn record_moved_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Absent.record_moved_worktree(workspace)
    }
}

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
