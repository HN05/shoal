//! The writes of a workspace's lifecycle: its moves, and the reservations
//! that hold it in a transient state, which excludes every other operation.
use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::lifecycle::{Abandon, Lifecycle, Reservation, lifecycle};
use shoal_store::records::Json;
use shoal_store::transitions::Transition;
use shoal_store::workspace_records::{StoredWorkspace, WorkspaceRecord};

use crate::state::WorkspaceState;
use shoal_protocol::events::SpaceEvent;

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
/// `from`. A conversion into the workspace learns in the same transaction
/// that it went back to preparing.
pub fn move_to(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<Transition<WorkspaceState>> {
    let error = error.map(str::to_owned);
    let moved = transition(tx, id, from, to, |stored| stored.error = error)?;
    if moved == Transition::Moved && to == WorkspaceState::Preparing {
        let retried = crate::conversions::decide::Event::PreparationRetried;
        crate::conversions::pending::change(tx, id, &retried)?;
    }
    Ok(moved)
}

/// Move the workspace `id` to `to` while it holds one of `from`, keeping
/// the error it records.
pub fn move_keeping_error(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
) -> Result<Transition<WorkspaceState>> {
    transition(tx, id, from, to, |_| {})
}

/// Move the workspace `id` to `to` while it holds one of `from`, with its
/// record as `change` leaves it, and journal the move.
fn transition(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    change: impl FnOnce(&mut StoredWorkspace),
) -> Result<Transition<WorkspaceState>> {
    let Some(Lifecycle { state, .. }) = lifecycle(&tx.state(), id) else {
        return Ok(Transition::Gone);
    };
    let stored = shoal_store::workspace_records::stored(&tx.state(), id).unwrap_or_default();
    let stored = moved(stored, state, to, change);
    let error = stored.error.clone();
    let record = Json::<WorkspaceRecord>::new(stored);
    let moved = WorkspaceLifecycle::transition_with(tx, id, from, to, &[("record", &record)])?;
    crate::spaces::records::put_records(tx, id)?;
    if moved == Transition::Moved
        && let Some(event) = journaled(state, to, error.as_deref())
    {
        shoal_store::journal::append_caused(tx, id, event, None, error.as_deref())?;
    }
    Ok(moved)
}

/// The event a move from `from` to `to` journals, which ends with `error`:
/// a workspace that became ready without an error, or one whose setup
/// failed.
fn journaled(from: WorkspaceState, to: WorkspaceState, error: Option<&str>) -> Option<SpaceEvent> {
    use WorkspaceState::{Failed, Preparing, Ready, Reconciling};
    match (from, to) {
        (Preparing | Failed | Reconciling, Ready) if error.is_none() => Some(SpaceEvent::Ready),
        (Preparing, Failed) => Some(SpaceEvent::SetupFailed),
        _ => None,
    }
}

/// The record of a workspace in `state` that moves to `to`, as `change`
/// leaves it, counting a change of state.
fn moved(
    mut stored: StoredWorkspace,
    state: WorkspaceState,
    to: WorkspaceState,
    change: impl FnOnce(&mut StoredWorkspace),
) -> StoredWorkspace {
    change(&mut stored);
    if state != to {
        stored.lifecycle_generation += 1;
    }
    stored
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

/// Hold the workspace `id` in `held` while it holds one of `from`. A
/// reservation dropped before it ends hands the workspace to `abandon`.
pub fn hold(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    held: WorkspaceState,
    abandon: Arc<dyn Abandon>,
) -> Result<Hold> {
    let Some(Lifecycle {
        state: previous, ..
    }) = lifecycle(&tx.state(), id)
    else {
        return Ok(Hold::Gone);
    };
    match transition(tx, id, from, held, |_| {})? {
        Transition::Moved => {}
        Transition::Stale(current) => return Ok(Hold::Stale(current)),
        Transition::Gone => return Ok(Hold::Gone),
    }
    let Some(Lifecycle { generation, .. }) = lifecycle(&tx.state(), id) else {
        bail!("{id} went as it was held");
    };
    let reservation = Reservation::new(tx, id.clone(), held, previous, generation, abandon);
    Ok(Hold::Held(reservation))
}

/// Move the workspace `reservation` holds on to `to`, recording `error`. A
/// workspace that went, or that another operation already moved to `to`,
/// needs nothing more; one another operation moved elsewhere is refused.
/// The caller ends `reservation` once the transaction commits, so a
/// rollback still fails the workspace it leaves held.
pub fn finish(
    tx: &Write<'_>,
    reservation: &Reservation,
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
