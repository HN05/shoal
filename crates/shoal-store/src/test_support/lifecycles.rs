use std::sync::Arc;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::Write;
use crate::lifecycle::{Abandon, Lifecycle, Reservation, lifecycle, worktree_lifecycle};

/// From whatever state it holds, as a test does to start there.
/// `shoal-spaces` declares the moves its own code makes, which tests of the
/// crates below it cannot name.
pub fn put_workspace(db: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    let workspace = crate::spaces::workspace_row(&db.state(), id).cloned();
    let mut workspace = workspace.context("no workspace record")?;
    workspace.state = state;
    db.put_in_any_state(&crate::workspace_records::WorkspaceWriter::new(), workspace);
    Ok(())
}

pub fn put_workspace_with(
    db: &Write<'_>,
    id: &SpaceId,
    state: WorkspaceState,
    error: Option<&str>,
) -> Result<()> {
    super::seeds::set_workspace_error(db, id, error)?;
    put_workspace(db, id, state)
}

/// On a database a test opened itself, such as a daemon's.
pub fn put_workspace_in(db: &mut Connection, id: &str, state: WorkspaceState) -> Result<()> {
    let tx = super::write(db)?;
    put_workspace(&tx, &id.into(), state)?;
    tx.commit()
}

/// Hold the settled workspace in `state`.
pub fn reserve(tx: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<Reservation> {
    let previous = lifecycle(&tx.state(), id)
        .context("no workspace record")?
        .state;
    if ![WorkspaceState::Ready, WorkspaceState::Failed].contains(&previous) {
        bail!("workspace is {previous}");
    }
    put_workspace(tx, id, state)?;
    let held = lifecycle(&tx.state(), id).context("no workspace record")?;
    let worktree = crate::spaces::worktree_of(&tx.state(), id).context("no worktree")?;
    let generation = held.generation;
    Ok(Reservation::new(
        tx,
        worktree,
        state,
        previous,
        generation,
        kept(),
    ))
}

/// Return the workspace to the state it was reserved from, unless it moved on.
pub fn release(tx: &Write<'_>, reservation: Reservation, error: Option<&str>) -> Result<()> {
    let worktree = reservation.worktree();
    let held = worktree_lifecycle(&tx.state(), worktree);
    if held.is_some_and(|Lifecycle { state, .. }| state == reservation.held()) {
        let worker = crate::spaces::working_in(&tx.state(), worktree)
            .next()
            .map(|space| space.id.clone());
        let id = worker.context("no workspace record")?;
        put_workspace_with(tx, &id, reservation.previous(), error)?;
    }
    reservation.end();
    Ok(())
}

/// Leaves the workspace held, as a daemon that stops leaves it.
struct Kept;

impl Abandon for Kept {
    fn abandoned(&self, _: &Reservation) {}
}

pub fn kept() -> Arc<dyn Abandon> {
    Arc::new(Kept)
}
