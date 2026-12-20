//! Workspace lifecycle reservations: a transient state that excludes every
//! other lifecycle operation, the state it leaves the workspace in, and
//! waiting for such a state to pass.

use crate::Spaces;
use crate::{state::WorkspaceState, store};
use anyhow::{Result, anyhow, bail, ensure};
use shoal_daemon_base::claims::{ClaimKind, records as claims, require_resources_free};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

use super::lifecycle::{Hold, finish, move_space_to};
use shoal_store::lifecycle::{Abandon, Lifecycle, lifecycle};
pub use shoal_store::lifecycle::{Generation, Reservation};
use std::sync::Arc;

impl Spaces {
    /// Move the workspace `id` to `to` with `error` while it holds one of
    /// `from`. The caller decides what a stale or gone workspace means.
    pub async fn move_state(
        &self,
        id: &SpaceId,
        from: &[WorkspaceState],
        to: WorkspaceState,
        error: Option<String>,
    ) -> Result<Transition<WorkspaceState>> {
        let (id, from) = (id.to_owned(), from.to_vec());
        self.store
            .write(move |tx| move_space_to(tx, &id, &from, to, error.as_deref()))
            .await
    }

    /// End the lifecycle operation that holds `reservation`, moving its
    /// workspace on to `to` with `error`.
    pub async fn finish_lifecycle(
        &self,
        reservation: Reservation,
        to: WorkspaceState,
        error: Option<String>,
    ) -> Result<()> {
        let finished = self.store.write(move |tx| {
            finish(tx, &reservation, to, error.as_deref())?;
            Ok(reservation)
        });
        finished.await?.end();
        Ok(())
    }

    /// End the lifecycle operation that holds `reservation`, returning its
    /// workspace to the state it had, with `error`.
    pub async fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> Result<()> {
        let previous = reservation.previous();
        self.finish_lifecycle(reservation, previous, error).await
    }

    /// Put the workspace `id` in `state` with `error`, from whatever state
    /// it holds, for a test that starts there.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn set_state(
        &self,
        id: &SpaceId,
        state: WorkspaceState,
        error: Option<String>,
    ) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| {
                let Some(Lifecycle { state: from, .. }) = lifecycle(&tx.state(), &id) else {
                    bail!("{id} went");
                };
                let moved = move_space_to(tx, &id, &[from], state, error.as_deref());
                anyhow::ensure!(moved? == Transition::Moved, "{id} went");
                Ok(())
            })
            .await
    }

    pub async fn lifecycle_generation(&self, id: &SpaceId) -> Result<Generation> {
        match self.lifecycle(id).await? {
            Some(lifecycle) => Ok(lifecycle.generation),
            None => bail!("workspace no longer exists"),
        }
    }

    /// Also true when the lifecycle changed since `seen`, as an operation
    /// that came and went changes it. A chat has none.
    pub async fn reserved_since(&self, id: &SpaceId, seen: Option<Generation>) -> Result<bool> {
        Ok(match self.lifecycle(id).await? {
            Some(Lifecycle { state, generation }) => state.passes() || seen != Some(generation),
            None => seen.is_some(),
        })
    }

    /// Gives up with the error `wanted` returns, which it asks each time it
    /// looks. Returns the generation the workspace then has.
    pub async fn await_reservation_end(
        &self,
        id: &SpaceId,
        wanted: impl Fn() -> Result<()>,
    ) -> Result<Generation> {
        let mut changed = store::lifecycle::watch(&self.store, id);
        loop {
            wanted()?;
            match self.lifecycle(id).await? {
                None => bail!("workspace no longer exists"),
                Some(lifecycle) if lifecycle.state.passes() => {
                    changed.changed().await;
                }
                Some(lifecycle) => return Ok(lifecycle.generation),
            }
        }
    }

    /// What fails a workspace whose reservation was dropped before it
    /// ended.
    pub(crate) fn abandoned(&self) -> Arc<dyn Abandon> {
        Arc::new(crate::lifecycle::abandoned::Abandoned::new(
            self.store.clone(),
        ))
    }

    async fn lifecycle(&self, id: &SpaceId) -> Result<Option<Lifecycle>> {
        Ok(lifecycle(&self.store.state(), id))
    }

    /// Excludes every other lifecycle operation until
    /// [`finish_lifecycle`](Self::finish_lifecycle) ends it.
    pub async fn reserve_lifecycle(
        &self,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<Reservation> {
        self.reserve_lifecycle_with(id, state, RemovalRules::default())
            .await
    }

    /// Checks without reserving, so a batch can check every target before
    /// acting on any.
    pub async fn check_lifecycle(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .read(move |db| {
                require_resources_free(db.state(), &id)?;
                let from = reservable_from(db, &id, None, RemovalRules::default())?;
                match lifecycle(db.state(), &id) {
                    Some(Lifecycle { state, .. }) if from.contains(&state) => Ok(()),
                    Some(Lifecycle { state, .. }) => Err(held_by_another(state)),
                    None => Err(gone()),
                }
            })
            .await
    }

    /// Holds the worktree of `workspace` for its removal by the space that
    /// acts in it, whether or not that space's agent works there.
    pub async fn reserve_lifecycle_for_removal(
        &self,
        workspace: &crate::model::Workspace,
        rules: RemovalRules,
    ) -> Result<Reservation> {
        let worktree = Some(workspace.repository.worktree.id.clone());
        let removing = WorkspaceState::Removing;
        (self.reserve_held(&workspace.id, worktree, removing, rules, |_| Ok(()))).await
    }

    async fn reserve_lifecycle_with(
        &self,
        id: &SpaceId,
        state: WorkspaceState,
        rules: RemovalRules,
    ) -> Result<Reservation> {
        self.reserve_checked(id, state, rules, |_| Ok(())).await
    }

    pub(crate) async fn reserve_checked(
        &self,
        id: &SpaceId,
        state: WorkspaceState,
        rules: RemovalRules,
        check: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
    ) -> Result<Reservation> {
        self.reserve_held(id, None, state, rules, check).await
    }

    /// Holds `worktree` for the space `id`, or without one the worktree that
    /// space works in.
    async fn reserve_held(
        &self,
        id: &SpaceId,
        worktree: Option<WorktreeId>,
        state: WorkspaceState,
        rules: RemovalRules,
        check: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
    ) -> Result<Reservation> {
        let (id, abandon) = (id.to_owned(), self.abandoned());
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let worktree =
                    worktree.or_else(|| shoal_store::spaces::worktree_of(&tx.state(), &id));
                let creating = (worktree.as_ref()).is_some_and(|worktree| {
                    claims::held(&tx.state(), ClaimKind::Creation, worktree.as_str())
                });
                ensure!(
                    !creating,
                    "the workspace's worktree is being created; wait for creation to finish"
                );
                check(&tx.read())?;
                if rules.unattended {
                    let current = crate::spaces::snapshot::state(&tx.read(), &*records, &id)?;
                    shoal_protocol::target_checks::cleanup::require_unclaimed(&current)?;
                }
                // A permit hook excludes lifecycle transitions while it runs.
                require_resources_free(&tx.state(), &id)?;
                hold(tx, &id, worktree.as_ref(), state, rules, abandon)
            })
            .await
    }
}

/// Hold `worktree` in `state` for the space `id`, refusing one another
/// operation holds.
fn hold(
    tx: &Write<'_>,
    id: &SpaceId,
    worktree: Option<&WorktreeId>,
    state: WorkspaceState,
    rules: RemovalRules,
    abandon: Arc<dyn Abandon>,
) -> Result<Reservation> {
    let Some(worktree) = worktree else {
        return Err(gone());
    };
    let from = reservable_from(&tx.read(), id, Some(state), rules)?;
    held(super::lifecycle::hold(tx, worktree, &from, state, abandon)?)
}

/// The reservation `hold` made, refusing a workspace another operation
/// holds, or one that went.
pub(crate) fn held(hold: Hold) -> Result<Reservation> {
    match hold {
        Hold::Held(reservation) => Ok(reservation),
        Hold::Stale(current) => Err(held_by_another(current)),
        Hold::Gone => Err(gone()),
    }
}

/// The states a lifecycle operation that holds the workspace `id` in
/// `state`, or that only checks when `None`, takes it from. Refuses a
/// workspace whose rename or move is pending.
fn reservable_from(
    db: &Read<'_>,
    id: &SpaceId,
    state: Option<WorkspaceState>,
    rules: RemovalRules,
) -> Result<Vec<WorkspaceState>> {
    // Removal checks pending intent after reserving the lifecycle, so a
    // confirmed-deleted worktree can release its ownership.
    if state != Some(WorkspaceState::Reconciling) && !rules.allow_pending_rename {
        super::branch_change::ensure_unchanging(db.state(), id)?;
    }
    store::ensure_no_pending_move(db.state(), id)?;
    let awaiting_setup =
        rules.awaiting_setup && crate::executions::execution_count(db.state(), id, None) == 0;
    Ok(WorkspaceState::ALL
        .iter()
        .copied()
        .filter(|state| {
            shoal_protocol::target_checks::lifecycle::reservable(*state, awaiting_setup)
        })
        .collect())
}

fn held_by_another(current: WorkspaceState) -> anyhow::Error {
    match current {
        WorkspaceState::Removing => {
            anyhow!("workspace is already being removed; it will disappear shortly")
        }
        current => anyhow!(
            "workspace is {current}; wait for that operation to finish before another lifecycle operation"
        ),
    }
}

fn gone() -> anyhow::Error {
    anyhow!("workspace no longer exists")
}

/// What reserving for removal accepts besides a ready or failed workspace.
#[derive(Clone, Copy, Default)]
pub struct RemovalRules {
    pub unattended: bool,
    /// A pending rename, which removing a deleted worktree releases.
    pub allow_pending_rename: bool,
    /// A preparing workspace whose setup never started. The caller waited
    /// for its creation to end and holds the repository's Git gate, under
    /// which setup starts.
    pub awaiting_setup: bool,
}

#[cfg(test)]
mod tests;
