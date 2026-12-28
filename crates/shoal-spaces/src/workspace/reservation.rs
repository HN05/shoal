use crate::Spaces;
use crate::{state::WorkspaceState, store};
use anyhow::{Result, anyhow, bail, ensure};
use shoal_daemon_base::claims::{ClaimKind, records as claims, require_resources_free};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::transitions::Transition;
use shoal_store::{Read, Write};

use super::lifecycle::{Hold, OnInterrupt, finish, move_space_to};
use shoal_store::lifecycle::{Abandon, Lifecycle, lifecycle, worktree_lifecycle};
pub use shoal_store::lifecycle::{Generation, Reservation};
use std::sync::Arc;

impl Spaces {
    /// The caller decides what a stale or gone workspace means.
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

    pub async fn release_lifecycle(
        &self,
        reservation: Reservation,
        error: Option<String>,
    ) -> Result<()> {
        let previous = reservation.previous();
        self.finish_lifecycle(reservation, previous, error).await
    }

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

    pub async fn lifecycle_generation(&self, worktree: &WorktreeId) -> Result<Generation> {
        match self.worktree_lifecycle(worktree) {
            Some(lifecycle) => Ok(lifecycle.generation),
            None => bail!("workspace no longer exists"),
        }
    }

    /// Also true when the lifecycle changed since `seen`, as an operation that
    /// came and went changes it.
    pub async fn reserved_since(
        &self,
        worktree: &WorktreeId,
        seen: Option<Generation>,
    ) -> Result<bool> {
        Ok(match self.worktree_lifecycle(worktree) {
            Some(Lifecycle { state, generation }) => state.passes() || seen != Some(generation),
            None => seen.is_some(),
        })
    }

    pub async fn await_reservation_end(
        &self,
        worktree: &WorktreeId,
        wanted: impl Fn() -> Result<()>,
    ) -> Result<Generation> {
        let mut changed = store::lifecycle::watch_worktree(&self.store, worktree);
        loop {
            wanted()?;
            match self.worktree_lifecycle(worktree) {
                None => bail!("workspace no longer exists"),
                Some(lifecycle) if lifecycle.state.passes() => {
                    changed.changed().await;
                }
                Some(lifecycle) => return Ok(lifecycle.generation),
            }
        }
    }

    pub(crate) fn abandoned(&self) -> Arc<dyn Abandon> {
        Arc::new(crate::lifecycle::abandoned::Abandoned::new(
            self.store.clone(),
        ))
    }

    fn worktree_lifecycle(&self, worktree: &WorktreeId) -> Option<Lifecycle> {
        worktree_lifecycle(&self.store.state(), worktree)
    }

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
                let worktree = shoal_store::spaces::worktree_of(db.state(), &id);
                let rules = RemovalRules::default();
                let from = reservable_from(db, &id, worktree.as_ref(), None, rules)?;
                match lifecycle(db.state(), &id) {
                    Some(Lifecycle { state, .. }) if from.contains(&state) => Ok(()),
                    Some(Lifecycle { state, .. }) => Err(held_by_another(state)),
                    None => Err(gone()),
                }
            })
            .await
    }

    pub async fn reserve_lifecycle_for_removal(
        &self,
        workspace: &crate::model::Workspace,
        rules: RemovalRules,
    ) -> Result<Reservation> {
        self.reserve_worktree_lifecycle(workspace, WorkspaceState::Removing, rules)
            .await
    }

    /// Reserves the worktree `workspace` shows, which its space may only have
    /// access to rather than work in.
    pub(crate) async fn reserve_worktree_lifecycle(
        &self,
        workspace: &crate::model::Workspace,
        state: WorkspaceState,
        rules: RemovalRules,
    ) -> Result<Reservation> {
        let worktree = Some(workspace.repository.worktree.id.clone());
        (self.reserve_held(&workspace.id, worktree, state, rules, |_| Ok(()))).await
    }

    /// Held as stopping so nothing new, such as a lease, starts there for the
    /// space that leaves it.
    pub(crate) async fn reserve_kept_worktree(&self, leaving: &SpaceId) -> Result<Reservation> {
        let rules = RemovalRules {
            on_interrupt: OnInterrupt::Return,
            ..RemovalRules::default()
        };
        (self.reserve_lifecycle_with(leaving, WorkspaceState::Stopping, rules)).await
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
    let from = reservable_from(&tx.read(), id, Some(worktree), Some(state), rules)?;
    let holding = (state, rules.on_interrupt);
    held(super::lifecycle::hold_with(
        tx, worktree, &from, holding, abandon,
    )?)
}

pub(crate) fn held(hold: Hold) -> Result<Reservation> {
    match hold {
        Hold::Held(reservation) => Ok(reservation),
        Hold::Stale(current) => Err(held_by_another(current)),
        Hold::Gone => Err(gone()),
    }
}

fn reservable_from(
    db: &Read<'_>,
    id: &SpaceId,
    worktree: Option<&WorktreeId>,
    state: Option<WorkspaceState>,
    rules: RemovalRules,
) -> Result<Vec<WorkspaceState>> {
    // Removal checks pending intent after reserving the lifecycle, so a
    // confirmed-deleted worktree can release its ownership.
    if state != Some(WorkspaceState::Reconciling) && !rules.allow_pending_rename {
        super::branch_change::ensure_unchanging(db.state(), id)?;
    }
    if let Some(worktree) = worktree {
        store::ensure_no_pending_move(db.state(), worktree)?;
    }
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

#[derive(Clone, Copy, Default)]
pub struct RemovalRules {
    pub unattended: bool,
    pub allow_pending_rename: bool,
    /// The caller waited for its creation to end and holds the repository's Git
    /// gate, under which setup starts.
    pub awaiting_setup: bool,
    pub on_interrupt: OnInterrupt,
}

#[cfg(test)]
mod tests;
