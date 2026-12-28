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

/// A conversion into a space that works there learns in the same transaction
/// that it went back to preparing.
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

pub fn move_keeping_error(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    to: WorkspaceState,
) -> Result<Transition<WorkspaceState>> {
    transition(tx, id, from, to, |_| {})
}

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
        row.returns_to = None;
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

fn workers(tx: &Write<'_>, id: &WorktreeId) -> Vec<SpaceId> {
    (shoal_store::spaces::working_in(&tx.state(), id))
        .map(|space| space.id.clone())
        .collect()
}

fn journaled(from: WorkspaceState, to: WorkspaceState, error: Option<&str>) -> Option<SpaceEvent> {
    use WorkspaceState::{Failed, Preparing, Ready, Reconciling};
    match (from, to) {
        (Preparing | Failed | Reconciling, Ready) if error.is_none() => Some(SpaceEvent::Ready),
        (Preparing, Failed) => Some(SpaceEvent::SetupFailed),
        _ => None,
    }
}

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

/// Ends a hold whose operation no longer runs.
pub fn interrupt(
    tx: &Write<'_>,
    id: &WorktreeId,
    held: WorkspaceState,
    error: &str,
) -> Result<Transition<WorkspaceState>> {
    let returns_to =
        (shoal_store::spaces::worktree_row(&tx.state(), id)).and_then(|row| row.returns_to);
    match returns_to {
        Some(previous) => move_keeping_error(tx, id, &[held], previous),
        None => move_to(tx, id, &[held], WorkspaceState::Failed, Some(error)),
    }
}

#[must_use]
#[derive(Debug)]
pub enum Hold {
    Held(Reservation),
    Stale(WorkspaceState),
    Gone,
}

/// What an interruption does to the worktree an operation holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnInterrupt {
    #[default]
    Fail,
    /// For an operation that changes nothing in the worktree.
    Return,
}

/// A reservation dropped before it ends hands the worktree to `abandon`.
pub fn hold(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    held: WorkspaceState,
    abandon: Arc<dyn Abandon>,
) -> Result<Hold> {
    hold_with(tx, id, from, (held, OnInterrupt::Fail), abandon)
}

pub fn hold_with(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: &[WorkspaceState],
    (held, on_interrupt): (WorkspaceState, OnInterrupt),
    abandon: Arc<dyn Abandon>,
) -> Result<Hold> {
    let Some(Lifecycle {
        state: previous, ..
    }) = worktree_lifecycle(&tx.state(), id)
    else {
        return Ok(Hold::Gone);
    };
    match move_keeping_error(tx, id, from, held)? {
        Transition::Moved => {}
        Transition::Stale(current) => return Ok(Hold::Stale(current)),
        Transition::Gone => return Ok(Hold::Gone),
    }
    if on_interrupt == OnInterrupt::Return {
        crate::spaces::records::update_worktree(tx, id, |row| row.returns_to = Some(previous));
    }
    let Some(Lifecycle { generation, .. }) = worktree_lifecycle(&tx.state(), id) else {
        bail!("{id} went as it was held");
    };
    let reservation = Reservation::new(tx, id.clone(), held, previous, generation, abandon);
    Ok(Hold::Held(reservation))
}

/// The caller ends `reservation` once the transaction commits, so a rollback
/// still fails the workspace it leaves held.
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
