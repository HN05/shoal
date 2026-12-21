use std::sync::Arc;

use anyhow::{Context, Result};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::Write;
use crate::lifecycle::{Abandon, Reservation};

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

/// Leaves the workspace held, as a daemon that stops leaves it.
struct Kept;

impl Abandon for Kept {
    fn abandoned(&self, _: &Reservation) {}
}

pub fn kept() -> Arc<dyn Abandon> {
    Arc::new(Kept)
}
