//! The moves tests make to put a workspace in the state they start from,
//! and reservations whose drop changes nothing.
use std::sync::Arc;

use anyhow::{Context, Result};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::Write;
use crate::lifecycle::{Abandon, Reservation};

/// Put the workspace `id` in `state`, from whatever state it holds, as a
/// test does to start there. `shoal-spaces` declares the moves its own code
/// makes, which tests of the crates below it cannot name.
pub fn put_workspace(db: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    let workspace = crate::spaces::workspace_row(&db.state(), id).cloned();
    let mut workspace = workspace.context("no workspace record")?;
    workspace.state = state;
    db.put_in_any_state(&crate::workspace_records::WorkspaceWriter::new(), workspace);
    Ok(())
}

/// [`put_workspace`], recording `error` with the state.
pub fn put_workspace_with(
    db: &Write<'_>,
    id: &SpaceId,
    state: WorkspaceState,
    error: Option<&str>,
) -> Result<()> {
    super::seeds::set_workspace_error(db, id, error)?;
    put_workspace(db, id, state)
}

/// [`put_workspace`] in a transaction of its own on `db`, a database a test
/// opened itself, such as a daemon's.
pub fn put_workspace_in(db: &mut Connection, id: &str, state: WorkspaceState) -> Result<()> {
    let tx = super::write(db)?;
    put_workspace(&tx, &id.into(), state)?;
    tx.commit()
}

/// Leaves held the workspace of a reservation a test dropped before it
/// ended, as a daemon that stops leaves it.
struct Kept;

impl Abandon for Kept {
    fn abandoned(&self, _: &Reservation) {}
}

/// What a test's reservation does once dropped before it ended: nothing.
pub fn kept() -> Arc<dyn Abandon> {
    Arc::new(Kept)
}
