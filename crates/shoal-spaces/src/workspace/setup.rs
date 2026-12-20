//! The records of a workspace's setup: the move that reserves the workspace
//! for it, and the state its end leaves.
use anyhow::Result;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::move_to;
use crate::state::WorkspaceState::{Failed, Preparing, Ready};

/// Reserve the worktree `id`, ready, failed or preparing, for its setup,
/// clearing what an earlier one recorded. Returns whether it was.
pub fn reserve(tx: &Write<'_>, id: &WorktreeId) -> Result<bool> {
    match move_to(
        tx,
        id,
        shoal_protocol::target_checks::SETUP_STATES,
        Preparing,
        None,
    )? {
        Transition::Moved => {}
        Transition::Stale(_) | Transition::Gone => return Ok(false),
    }
    crate::spaces::records::update_worktree(tx, id, |row| {
        row.setup_finished = false;
        row.setup_skipped = false;
    });
    Ok(true)
}

/// End the setup of the worktree `id` while it prepares: ready without an
/// `error`, failed with one.
pub fn end(tx: &Write<'_>, id: &WorktreeId, error: Option<&str>) -> Result<()> {
    let state = match error {
        None => Ready,
        Some(_) => Failed,
    };
    match move_to(tx, id, &[Preparing], state, error)? {
        Transition::Moved => {}
        // Another operation, such as a removal, took the workspace.
        Transition::Stale(_) | Transition::Gone => return Ok(()),
    }
    crate::spaces::records::update_worktree(tx, id, |row| row.setup_finished = error.is_none());
    Ok(())
}

#[cfg(test)]
mod tests;
