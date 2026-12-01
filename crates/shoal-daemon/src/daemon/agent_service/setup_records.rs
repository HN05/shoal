//! The records of workspaces' setups and preparations.
use shoal_agents::daemon::SetupRecords;

use super::AgentRecords;
use crate::{
    daemon::{starts, workspace},
    model::PreparationWait,
    state::WorkspaceState::{Failed, Preparing, Ready},
};
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_spaces::workspace::lifecycle;
use shoal_store::transitions::Transition;

impl SetupRecords for AgentRecords {
    fn reserve_setup(&self, tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
        let from = [Ready, Failed, Preparing];
        match lifecycle::move_to(tx, id, &from, Preparing, None)? {
            Transition::Moved => {}
            Transition::Stale(_) | Transition::Gone => return Ok(false),
        }
        tx.execute(
            "UPDATE workspaces SET setup_finished=0,setup_skipped=0 WHERE id=?1",
            [id],
        )?;
        Ok(true)
    }

    fn end_setup(&self, tx: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
        let state = match error {
            None => Ready,
            Some(_) => Failed,
        };
        match lifecycle::move_to(tx, id, &[Preparing], state, error)? {
            Transition::Moved => {}
            // Another operation, such as a removal, took the workspace.
            Transition::Stale(_) | Transition::Gone => return Ok(()),
        }
        tx.execute(
            "UPDATE workspaces SET setup_finished=?2 WHERE id=?1",
            params![id, error.is_none()],
        )?;
        Ok(())
    }

    fn preparation_waits(&self, db: &Connection, id: &SpaceId) -> Result<Option<PreparationWait>> {
        workspace::preparation_waits(db, id)
    }

    fn note_preparation_stopped(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        starts::note_stopped(db, id)
    }
}

#[cfg(test)]
mod tests;
