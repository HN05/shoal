//! The writes of a workspace's lifecycle: its moves, and the reservations
//! that hold it in a transient state, which excludes every other operation.
use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Write;
use shoal_store::lifecycle::{Abandon, Lifecycle, Reservation, worktree_lifecycle};
use shoal_store::transitions::Transition;
use shoal_store::workspace_records::StoredWorkspace;

use crate::state::WorkspaceState;
use shoal_protocol::events::SpaceEvent;

/// Move the worktree `id` to `to` with `error` while it holds one of
/// `from`. A conversion into a space that works there learns in the same
/// transaction that it went back to preparing.
pub fn move_to(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<Transition<WorkspaceState>> {
    let error = error.map(str::to_owned);
    let moved = transition(tx, id, from, to, |stored| stored.error = error)?;
    if moved == Transition::Moved && to == WorkspaceState::Preparing {
        let retried = crate::conversions::decide::Event::PreparationRetried;
        for space in workers(tx, id) {
            crate::conversions::pending::change(tx, &space, &retried)?;
        }
    }
    Ok(moved)
}

/// [`move_to`] for the worktree the space `id` works in; gone without one.
pub fn move_space_to(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    error: Option<&str>,
) -> Result<Transition<WorkspaceState>> {
    match shoal_store::spaces::worktree_of(&tx.state(), id) {
        Some(worktree) => move_to(tx, &worktree, from, to, error),
        None => Ok(Transition::Gone),
    }
}

/// [`hold`] the worktree the space `id` works in; gone without one.
pub fn hold_space(
    tx: &Write<'_>,
    id: &SpaceId,
    from: &[WorkspaceState],
    held: WorkspaceState,
    abandon: Arc<dyn Abandon>,
) -> Result<Hold> {
    match shoal_store::spaces::worktree_of(&tx.state(), id) {
        Some(worktree) => hold(tx, &worktree, from, held, abandon),
        None => Ok(Hold::Gone),
    }
}

/// Move the worktree `id` to `to` while it holds one of `from`, keeping
/// the error it records.
pub fn move_keeping_error(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    to: WorkspaceState,
) -> Result<Transition<WorkspaceState>> {
    transition(tx, id, from, to, |_| {})
}

/// Move the worktree `id` to `to` while it holds one of `from`, with its
/// record as `change` leaves it, and journal the move in the spaces that
/// work there.
fn transition(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    to: WorkspaceState,
    change: impl FnOnce(&mut StoredWorkspace),
) -> Result<Transition<WorkspaceState>> {
    let Some(Lifecycle { state, .. }) = worktree_lifecycle(&tx.state(), id) else {
        return Ok(Transition::Gone);
    };
    if !from.contains(&state) {
        return Ok(Transition::Stale(state));
    }
    let stored = (shoal_store::spaces::worktree_row(&tx.state(), id))
        .map(|row| row.record.clone())
        .unwrap_or_default();
    let stored = moved(stored, state, to, change);
    let error = stored.error.clone();
    crate::spaces::records::update_worktree(tx, id, |row| {
        row.state = to;
        row.record = stored;
    });
    if let Some(event) = journaled(state, to, error.as_deref()) {
        for space in workers(tx, id) {
            let event = event.clone();
            shoal_store::journal::append_caused(tx, &space, event, None, error.as_deref())?;
        }
    }
    Ok(Transition::Moved)
}

/// The spaces whose agents work in the worktree `id`.
fn workers(tx: &Write<'_>, id: &WorktreeId) -> Vec<SpaceId> {
    (shoal_store::spaces::working_in(&tx.state(), id))
        .map(|space| space.id.clone())
        .collect()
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

/// Hold the worktree `id` in `held` while it holds one of `from`. A
/// reservation dropped before it ends hands the worktree to `abandon`.
pub fn hold(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    held: WorkspaceState,
    abandon: Arc<dyn Abandon>,
) -> Result<Hold> {
    let Some(Lifecycle {
        state: previous, ..
    }) = worktree_lifecycle(&tx.state(), id)
    else {
        return Ok(Hold::Gone);
    };
    match transition(tx, id, from, held, |_| {})? {
        Transition::Moved => {}
        Transition::Stale(current) => return Ok(Hold::Stale(current)),
        Transition::Gone => return Ok(Hold::Gone),
    }
    let Some(Lifecycle { generation, .. }) = worktree_lifecycle(&tx.state(), id) else {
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
    match move_to(tx, reservation.worktree(), &[held], to, error)? {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(current) if current == to => Ok(()),
        Transition::Stale(current) => bail!("workspace is {current}, no longer {held}"),
    }
}

#[cfg(test)]
mod tests;
