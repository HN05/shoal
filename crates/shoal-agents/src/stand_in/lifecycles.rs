//! The lifecycles of the workspaces a test records, in the service's store.
use anyhow::{Context, Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_protocol::state::WorkspaceState;
use shoal_store::lifecycle::{self, Generation, Hold, Lifecycle, Reservation};
use shoal_store::transitions::Transition;

use super::{NOT_HERE, Recorded};
use crate::daemon::Lifecycles;

impl Recorded {
    /// Where the lifecycle of the workspace `id` stands, while it exists.
    async fn lifecycle(&self, id: &SpaceId) -> Result<Option<Lifecycle>> {
        let id = id.to_owned();
        let store = self.store();
        store
            .write(move |db| shoal_store::lifecycle::lifecycle(db, &id))
            .await
    }
}

impl Lifecycles for Recorded {
    fn fail_preparation<'a>(&'a self, id: &'a SpaceId, error: String) -> BoxFuture<'a, Result<()>> {
        let id = id.to_owned();
        let store = self.store();
        Box::pin(async move {
            store
                .write(move |tx| {
                    use WorkspaceState::{Failed, Preparing};
                    match lifecycle::move_to(tx, &id, &[Preparing, Failed], Failed, Some(&error))? {
                        Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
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
                .write(move |tx| {
                    let settled = [WorkspaceState::Ready, WorkspaceState::Failed];
                    match Reservation::hold(tx, &id, &settled, state)? {
                        Hold::Held(reservation) => Ok(reservation),
                        Hold::Stale(held) => bail!("workspace is {held}"),
                        Hold::Gone => bail!(NOT_HERE),
                    }
                })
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
            let previous = reservation.previous();
            (store.write(move |tx| reservation.finish(tx, previous, error.as_deref()))).await
        })
    }

    fn reserved_since<'a>(
        &'a self,
        id: &'a SpaceId,
        seen: Option<Generation>,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            Ok(match self.lifecycle(id).await? {
                Some(lifecycle) => lifecycle.state.passes() || seen != Some(lifecycle.generation),
                None => seen.is_some(),
            })
        })
    }

    fn lifecycle_generation<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(async move { Ok(self.lifecycle(id).await?.context(NOT_HERE)?.generation) })
    }

    fn await_reservation_end<'a>(
        &'a self,
        id: &'a SpaceId,
        wanted: &'a (dyn Fn() -> Result<()> + Send + Sync),
    ) -> BoxFuture<'a, Result<Generation>> {
        Box::pin(async move {
            let store = self.store();
            let mut changed = store.watch_changes();
            loop {
                wanted()?;
                match self.lifecycle(id).await?.context(NOT_HERE)? {
                    lifecycle if lifecycle.state.passes() => changed.changed().await?,
                    lifecycle => return Ok(lifecycle.generation),
                }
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
