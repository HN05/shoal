//! The writes of a workspace's lifecycle: its moves, and the reservations
//! that hold it in a transient state, which excludes every other operation.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::lifecycle::{Lifecycle, Reservation, lifecycle};
use shoal_store::transitions::Transition;

use crate::state::WorkspaceState;

shoal_store::lifecycle! {
    /// Where a workspace's lifecycle stands. An operation that holds it in a
    /// transient state does so through a [`Reservation`].
    pub WorkspaceLifecycle(WorkspaceState) in workspaces.state by id: SpaceId {
        Preparing => Ready, Failed, Removing;
        Ready => Preparing, Stopping, Removing, Reconciling, Restoring, Updating, Failed;
        Failed => Preparing, Stopping, Removing, Reconciling, Restoring, Updating, Ready;
        Stopping => Ready, Failed;
        Removing => Preparing, Ready, Failed;
        Reconciling => Ready, Failed;
        Restoring => Ready, Failed;
        Updating => Ready, Failed;
    }
}

/// Move the workspace `id` to `to` with `error` while it holds one of
/// `from`. The error goes in the move's own statement, since the triggers
/// that journal a move read it there. A conversion into the workspace
/// learns of the move in the same transaction, so it keeps that the
/// workspace got past its setup even when a crash loses the report of the
/// setup's end.
pub fn move_to(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<Transition<WorkspaceState>> {
    let moved = WorkspaceLifecycle::transition_with(tx, id, from, to, &[("error", &error)])?;
    if moved == Transition::Moved {
        let event = crate::conversions::decide::Event::WorkspaceMoved;
        crate::conversions::pending::change(tx, id, &event)?;
    }
    Ok(moved)
}

/// What [`hold`] found.
#[must_use]
#[derive(Debug)]
pub enum Hold {
    Held(Reservation),
    /// The workspace holds this state, which is none of those it is held
    /// from.
    Stale(WorkspaceState),
    Gone,
}

/// Hold the workspace `id` in `held` while it holds one of `from`.
pub fn hold(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    held: WorkspaceState,
) -> Result<Hold> {
    let Some(Lifecycle {
        state: previous, ..
    }) = lifecycle(tx, id)?
    else {
        return Ok(Hold::Gone);
    };
    Ok(match WorkspaceLifecycle::transition(tx, id, from, held)? {
        Transition::Moved => Hold::Held(Reservation::new(id.clone(), held, previous)),
        Transition::Stale(current) => Hold::Stale(current),
        Transition::Gone => Hold::Gone,
    })
}

/// Move the workspace `reservation` holds on to `to`, recording `error`. A
/// workspace that went, or that another operation already moved to `to`,
/// needs nothing more; one another operation moved elsewhere is refused.
pub fn finish(
    tx: &Write<'_>,
    reservation: Reservation,
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<()> {
    let held = reservation.held();
    match move_to(tx, reservation.id(), &[held], to, error)? {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(current) if current == to => Ok(()),
        Transition::Stale(current) => bail!("workspace is {current}, no longer {held}"),
    }
}

#[cfg(test)]
mod tests;
