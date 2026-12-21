use anyhow::Result;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::move_to;
use crate::state::WorkspaceState::{Failed, Preparing, Ready};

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
