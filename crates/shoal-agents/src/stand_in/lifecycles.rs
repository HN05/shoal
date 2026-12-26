//! The lifecycles of the workspaces a test records, in the service's store.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::Workspace;
use shoal_protocol::state::WorkspaceState;
use shoal_store::lifecycle::{Generation, Lifecycle, Reservation};
use shoal_store::test_support::lifecycles::{self, put_workspace_with};

use super::{NOT_HERE, Recorded};
use crate::daemon::Lifecycles;

impl Recorded {
    fn lifecycle(&self, worktree: &WorktreeId) -> Option<Lifecycle> {
        shoal_store::lifecycle::worktree_lifecycle(&self.store().state(), worktree)
    }
}

impl Lifecycles for Recorded {
    fn fail_preparation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        error: String,
    ) -> BoxFuture<'a, Result<()>> {
        let worktree = worktree.to_owned();
        let store = self.store();
        Box::pin(async move {
            store
                .write(move |tx| {
                    use WorkspaceState::{Failed, Preparing};
                    let state = tx.state();
                    let lifecycle = shoal_store::lifecycle::worktree_lifecycle(&state, &worktree);
                    let space = shoal_store::spaces::working_in(&state, &worktree).next();
                    match (lifecycle, space.map(|space| space.id.clone())) {
                        (Some(Lifecycle { state, .. }), Some(id))
                            if [Preparing, Failed].contains(&state) =>
                        {
                            put_workspace_with(tx, &id, Failed, Some(&error))
                        }
                        _ => Ok(()),
                    }
                })
                .await
        })
    }

    fn reserve_lifecycle<'a>(
        &'a self,
        id: &'a SpaceId,
        state: WorkspaceState,
    ) -> BoxFuture<'a, Result<Reservation>> {
        let id = id.to_owned();
        let store = self.store();
        Box::pin(async move {
            store
                .write(move |tx| lifecycles::reserve(tx, &id, state))
                .await
        })
    }

    fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> BoxFuture<'_, Result<()>> {
        let store = self.store();
        Box::pin(async move {
            store
                .write(move |tx| lifecycles::release(tx, reservation, error.as_deref()))
                .await
        })
    }

    fn reserved_since<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        seen: Option<Generation>,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            Ok(match self.lifecycle(worktree) {
                Some(lifecycle) => lifecycle.state.passes() || seen != Some(lifecycle.generation),
                None => seen.is_some(),
            })
        })
    }

    fn lifecycle_generation<'a>(
        &'a self,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(async move { Ok(self.lifecycle(worktree).context(NOT_HERE)?.generation) })
    }

    fn await_reservation_end<'a>(
        &'a self,
        worktree: &'a WorktreeId,
        wanted: &'a (dyn Fn() -> Result<()> + Send + Sync),
    ) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(async move {
            let mut changed = shoal_store::lifecycle::watch_worktree(&self.store(), worktree);
            loop {
                wanted()?;
                let lifecycle = self.lifecycle(worktree).context(NOT_HERE)?;
                if !lifecycle.state.passes() {
                    return Ok(lifecycle.generation);
                }
                changed.changed().await;
            }
        })
    }

    fn check_lifecycle<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.check_lifecycle(id)
    }

    /// No rename waits: the fixture renames no space.
    fn ensure_no_pending_rename<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Every worktree the fixture records is the workspace's own.
    fn verify_worktree<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
