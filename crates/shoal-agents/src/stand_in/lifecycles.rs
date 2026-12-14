//! The lifecycles of the workspaces a test records, in the service's store.
use anyhow::{Context, Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Workspace;
use shoal_protocol::state::WorkspaceState;
use shoal_store::lifecycle::{Generation, Lifecycle, Reservation};
use shoal_store::test_support::lifecycles::{kept, put_workspace, put_workspace_with};

use super::{NOT_HERE, Recorded};
use crate::daemon::Lifecycles;

impl Recorded {
    /// Where the lifecycle of the workspace `id` stands, while it exists.
    async fn lifecycle(&self, id: &SpaceId) -> Result<Option<Lifecycle>> {
        let id = id.to_owned();
        let store = self.store();
        store
            .write(move |db| Ok(shoal_store::lifecycle::lifecycle(&db.state(), &id)))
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
                    match shoal_store::lifecycle::lifecycle(&tx.state(), &id) {
                        Some(Lifecycle { state, .. }) if [Preparing, Failed].contains(&state) => {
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
                .write(move |tx| {
                    let settled = [WorkspaceState::Ready, WorkspaceState::Failed];
                    match shoal_store::lifecycle::lifecycle(&tx.state(), &id) {
                        Some(Lifecycle {
                            state: previous, ..
                        }) if settled.contains(&previous) => {
                            put_workspace(tx, &id, state)?;
                            let moved = shoal_store::lifecycle::lifecycle(&tx.state(), &id);
                            let generation = moved.context(NOT_HERE)?.generation;
                            let worktree = shoal_store::spaces::worktree_of(&tx.state(), &id);
                            Ok(Reservation::new(
                                tx,
                                worktree.context(NOT_HERE)?,
                                state,
                                previous,
                                generation,
                                kept(),
                            ))
                        }
                        Some(Lifecycle { state: held, .. }) => bail!("workspace is {held}"),
                        None => bail!(NOT_HERE),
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
            store
                .write(move |tx| {
                    let worktree = reservation.worktree();
                    let state = tx.state();
                    let worker = shoal_store::spaces::working_in(&state, worktree).next();
                    let id = worker.map(|space| space.id.clone());
                    drop(state);
                    match shoal_store::lifecycle::worktree_lifecycle(&tx.state(), worktree) {
                        Some(Lifecycle { state, .. }) if state == reservation.held() => {
                            let id = id.context(NOT_HERE)?;
                            put_workspace_with(tx, &id, reservation.previous(), error.as_deref())?;
                        }
                        _ => {}
                    }
                    reservation.end();
                    Ok(())
                })
                .await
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
