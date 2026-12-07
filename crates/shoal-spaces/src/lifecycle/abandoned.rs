//! Lifecycle operations that end without moving their workspace on, as
//! when the daemon stops or their work panics. A removal's workspace leaves
//! `removing` for `failed`, and its log says where its removal stopped, so
//! `shoal rm` finishes it. At startup, the files such a removal deleted
//! come back. Any other operation's workspace leaves its transient state
//! for `failed` too.
use crate::Spaces;
use crate::model::EventCause;
use shoal_store::Write;
use shoal_store::lifecycle::{Abandon, Generation, Reservation, lifecycle};
use shoal_store::transitions::Transition;
use std::sync::Arc;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    state::WorkspaceState,
    {
        events::{self, EventKind},
        log,
        store::Store,
    },
};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

/// How the error of a workspace begins that a stopped removal left failed.
/// A later removal looks for it to tell that what the worktree misses is
/// that removal's doing.
pub const STOPPED_REMOVAL: &str = "removal stopped";

/// Fails the workspace of a reservation dropped before it ended.
pub struct Abandoned {
    store: Store,
    /// Taken where the reservation is made, since it may be dropped on the
    /// store's thread, which runs outside the runtime. None outside one, as
    /// while the daemon stops, and startup then fails the workspace.
    runtime: Option<tokio::runtime::Handle>,
}

impl Abandoned {
    pub fn new(store: Store) -> Arc<dyn Abandon> {
        let runtime = tokio::runtime::Handle::try_current().ok();
        Arc::new(Self { store, runtime })
    }
}

impl Abandon for Abandoned {
    fn abandoned(&self, reservation: &Reservation) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let (store, id) = (self.store.clone(), reservation.id().clone());
        let (held, generation) = (reservation.held(), reservation.generation());
        runtime.spawn(async move {
            let failed = store.write({
                let id = id.clone();
                move |tx| fail_abandoned(tx, &id, held, generation)
            });
            if let Err(error) = failed.await {
                log!("an operation that ended early left {id} {held}: {error:#}");
            }
        });
    }
}

/// Fail the workspace `id` that an operation which ended early held in
/// `held` at `generation`. One another path moved on since, or held again,
/// stays as it is.
pub(crate) fn fail_abandoned(
    tx: &Write<'_>,
    id: &SpaceId,
    held: WorkspaceState,
    generation: Generation,
) -> Result<()> {
    let Some(lifecycle) = lifecycle(tx, id)? else {
        return Ok(());
    };
    if lifecycle.state != held || lifecycle.generation != generation {
        return Ok(());
    }
    if held == WorkspaceState::Removing {
        return fail_stopped_removal(tx, id, "its work ended early");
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
/// operations at startup.
pub fn fail_interrupted_removals(tx: &Write<'_>) -> Result<()> {
    let ids = tx
        .prepare("SELECT id FROM workspaces WHERE state=?1")?
        .query_map([WorkspaceState::Removing], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<SpaceId>>>()?;
    for id in ids {
        fail_stopped_removal(tx, &id, "the daemon stopped")?;
    }
    Ok(())
}

/// Records that the workspace stays, for that removal's cause.
fn fail_stopped_removal(tx: &Write<'_>, id: &SpaceId, why: &str) -> Result<()> {
    let number: Option<Option<SpaceNumber>> = tx
        .query_row(
            "SELECT number FROM spaces JOIN workspaces USING(id) WHERE id=?1 AND state=?2",
            params![id, WorkspaceState::Removing],
            |row| row.get(0),
        )
        .optional()?;
    let Some(number) = number else {
        return Ok(());
    };
    let space = number.map_or_else(|| id.to_string(), |number| number.to_string());
    let error = format!("{STOPPED_REMOVAL} when {why}; shoal rm {space} finishes it");
    let cause = started_cause(tx, id)?;
    super::retained::retain(tx, id, cause, &error)
}

fn started_cause(tx: &Connection, id: &SpaceId) -> Result<EventCause> {
    let started = events::newest_of(tx, id, &[EventKind::RemovalStarted])?;
    Ok((started.and_then(|started| started.cause)).unwrap_or(EventCause::Manual))
}

#[cfg(test)]
mod tests;
