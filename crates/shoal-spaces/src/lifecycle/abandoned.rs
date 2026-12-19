//! Lifecycle operations that end without moving their workspace on, as
//! when the daemon stops or their work panics. A removal's workspace leaves
//! `removing` for `failed`, and its log says where its removal stopped, so
//! `shoal rm` finishes it. At startup, the files such a removal deleted
//! come back. Any other operation's workspace leaves its transient state
//! for `failed` too.
use crate::Spaces;
use crate::model::EventCause;
use shoal_retry::Delays;
use shoal_store::Write;
use shoal_store::lifecycle::{Abandon, Generation, Reservation, worktree_lifecycle};
use shoal_store::transitions::Transition;
use std::time::Duration;

use anyhow::Result;
use backon::ExponentialBuilder;
use rusqlite::Connection;

use crate::{
    state::WorkspaceState,
    {
        events::{self, EventKind},
        log,
        store::Store,
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;

/// How the error of a workspace begins that a stopped removal left failed.
/// A later removal looks for it to tell that what the worktree misses is
/// that removal's doing.
pub const STOPPED_REMOVAL: &str = "removal stopped";

/// Fails the workspace of a reservation dropped before it ended.
pub struct Abandoned {
    store: Store,
    /// Taken where the reservation is made, since it may be dropped on the
    /// store's thread, which runs outside the runtime. None outside one, as
    /// while the daemon stops.
    runtime: Option<tokio::runtime::Handle>,
}

impl Abandoned {
    pub fn new(store: Store) -> Self {
        let runtime = tokio::runtime::Handle::try_current().ok();
        Self { store, runtime }
    }
}

impl Abandon for Abandoned {
    fn abandoned(&self, reservation: &Reservation) {
        let failing = Failing {
            store: self.store.clone(),
            worktree: reservation.worktree().clone(),
            held: reservation.held(),
            generation: reservation.generation(),
        };
        // Queued before the drop returns, so a hold queued after it finds
        // the workspace failed.
        let queued = self.store.try_queue_write(failing.write());
        let Some(runtime) = &self.runtime else {
            if queued.is_none() {
                log!(
                    "{} left {} for startup to fail",
                    failing.worktree,
                    failing.held
                );
            }
            return;
        };
        runtime.spawn(failing.until_stored(queued));
    }
}

/// The failure of a workspace whose operation ended early.
struct Failing {
    store: Store,
    worktree: WorktreeId,
    held: WorkspaceState,
    generation: Generation,
}

impl Failing {
    fn write(&self) -> impl FnOnce(&Write<'_>) -> Result<()> + Send + 'static {
        let (worktree, held, generation) = (self.worktree.clone(), self.held, self.generation);
        move |tx| fail_abandoned(tx, &worktree, held, generation)
    }

    /// Wait for the failure `queued`, or write it where the queue had no
    /// room, and write it again until the store stores it, as once a full
    /// disk has room again. A store that shuts down leaves it to startup.
    async fn until_stored(self, queued: Option<impl Future<Output = Result<()>>>) {
        let failed = match queued {
            Some(queued) => queued.await,
            None => self.store.write(self.write()).await,
        };
        let Err(error) = failed else {
            return;
        };
        let (id, held) = (&self.worktree, self.held);
        log!("an operation that ended early left {id} {held}, trying again: {error:#}");
        let stored = retried(
            || self.store.is_shut_down(),
            || self.store.write(self.write()),
        );
        if stored.await {
            log!("{id} failed after its {held} ended early");
        }
    }
}

/// Run `attempt` after each of the delays of [`retries`] until it succeeds,
/// and say whether it did before `stopped`.
async fn retried<F: Future<Output = Result<()>>>(
    stopped: impl Fn() -> bool,
    mut attempt: impl FnMut() -> F,
) -> bool {
    let mut delays = Delays::new(retries());
    while !stopped() {
        tokio::time::sleep(delays.take()).await;
        if attempt().await.is_ok() {
            return true;
        }
    }
    false
}

fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
}

/// Fail the worktree `id` that an operation which ended early held in
/// `held` at `generation`. One another path moved on since, or held again,
/// stays as it is.
pub(crate) fn fail_abandoned(
    tx: &Write<'_>,
    id: &WorktreeId,
    held: WorkspaceState,
    generation: Generation,
) -> Result<()> {
    let Some(lifecycle) = worktree_lifecycle(&tx.state(), id) else {
        return Ok(());
    };
    if lifecycle.state != held || lifecycle.generation != generation {
        return Ok(());
    }
    if held == WorkspaceState::Removing {
        return fail_stopped_worktree_removal(tx, id, "its work ended early");
    }
    let error = format!("{held} ended early; inspect before cleanup");
    let failed = WorkspaceState::Failed;
    match crate::workspace::lifecycle::move_to(tx, id, &[held], failed, Some(&error))? {
        Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

impl Spaces {
    /// Runs before anything else uses or readies the workspace, so no marker
    /// outlives startup to undo later deletions.
    pub async fn restore_interrupted_removals(&self) -> Result<()> {
        for workspace in self.list_workspaces().await? {
            let settled = self.settle_interrupted_removal(&workspace, workspace.state);
            if let Err(error) = settled.await {
                log!(
                    "files an interrupted removal of {} deleted not restored: {error:#}",
                    workspace.name
                );
            }
        }
        Ok(())
    }
}

/// Runs in the transaction that quarantines the other interrupted
/// operations at startup. The record of each worktree removed for every
/// space whose directory is still there, `intact`, goes, so no restore
/// takes a worktree that is here.
pub fn fail_interrupted_removals(tx: &Write<'_>, intact: &[WorktreeId]) -> Result<()> {
    let state = tx.state();
    let ids: Vec<WorktreeId> = (shoal_store::spaces::workspace_rows(&state))
        .filter(|workspace| workspace.state == WorkspaceState::Removing)
        .map(|workspace| workspace.id.clone())
        .collect();
    for id in ids {
        if intact.contains(&id) {
            crate::worktree_removals::records::forget(tx, &id);
        }
        fail_stopped_worktree_removal(tx, &id, "the daemon stopped")?;
    }
    Ok(())
}

/// Fail the worktree `id` whose removal stopped because `why`, retaining
/// each space that works there. A worktree no space works in, which its
/// last holder's removal held, fails on its own.
fn fail_stopped_worktree_removal(tx: &Write<'_>, id: &WorktreeId, why: &str) -> Result<()> {
    let workers: Vec<SpaceId> = (shoal_store::spaces::working_in(&tx.state(), id))
        .map(|space| space.id.clone())
        .collect();
    if workers.is_empty() {
        let (removing, failed) = ([WorkspaceState::Removing], WorkspaceState::Failed);
        let error =
            format!("{STOPPED_REMOVAL} when {why}; removing its last holder again finishes it");
        return match crate::workspace::lifecycle::move_to(tx, id, &removing, failed, Some(&error))?
        {
            Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
        };
    }
    for worker in &workers {
        fail_stopped_removal(tx, worker, why)?;
    }
    Ok(())
}

/// Records that the workspace stays, for that removal's cause.
fn fail_stopped_removal(tx: &Write<'_>, id: &SpaceId, why: &str) -> Result<()> {
    let state = tx.state();
    if shoal_store::spaces::workspace_state(&state, id) != Some(WorkspaceState::Removing) {
        return Ok(());
    }
    let next = match super::started::is_started(&state, id) {
        true => "Shoal tries it again",
        false => "removing it again finishes it",
    };
    let error = format!("{STOPPED_REMOVAL} when {why}; {next}");
    let cause = started_cause(tx, id)?;
    super::retained::retain(tx, id, cause, &error)
}

fn started_cause(tx: &Connection, id: &SpaceId) -> Result<EventCause> {
    let started = events::newest_of(tx, id, &[EventKind::RemovalStarted])?;
    Ok((started.and_then(|started| started.cause)).unwrap_or(EventCause::Manual))
}

#[cfg(test)]
mod tests;
