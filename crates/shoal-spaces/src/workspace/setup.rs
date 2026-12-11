//! The records of a workspace's setup: the move that reserves the workspace
//! for it, and the state its end leaves.
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::move_to;
use crate::state::WorkspaceState::{Failed, Preparing, Ready};

/// Reserve the workspace `id`, ready, failed or preparing, for its setup,
/// clearing what an earlier one recorded. Returns whether it was.
pub fn reserve(tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
    match move_to(tx, id, &[Ready, Failed, Preparing], Preparing, None)? {
        Transition::Moved => {}
        Transition::Stale(_) | Transition::Gone => return Ok(false),
    }
    tx.execute(
        "UPDATE workspaces SET setup_finished=0,setup_skipped=0 WHERE id=?1",
        [id],
    )?;
    crate::spaces::records::put_records(tx, id)?;
    Ok(true)
}

/// End the setup of the workspace `id` while it prepares: ready without an
/// `error`, failed with one.
pub fn end(tx: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
    let state = match error {
        None => Ready,
        Some(_) => Failed,
    };
    match move_to(tx, id, &[Preparing], state, error)? {
        Transition::Moved => {}
        // Another operation, such as a removal, took the workspace.
        Transition::Stale(_) | Transition::Gone => return Ok(()),
    }
    tx.execute(
        "UPDATE workspaces SET setup_finished=?2 WHERE id=?1",
        params![id, error.is_none()],
    )?;
    crate::spaces::records::put_records(tx, id)
}

#[cfg(test)]
mod tests;
