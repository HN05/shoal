//! The records of workspaces' setups and preparations.
use shoal_agents::daemon::SetupRecords;

use super::AgentRecords;
use crate::{
    daemon::{starts, workspace},
    model::PreparationWait,
    state::WorkspaceState,
};
use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

impl SetupRecords for AgentRecords {
    fn reserve_setup(&self, tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
        let reserved = tx.execute(
            "UPDATE workspaces SET state=?2,error=NULL,setup_finished=0,setup_skipped=0
             WHERE id=?1 AND state IN (?3,?4,?2)",
            params![
                id,
                WorkspaceState::Preparing,
                WorkspaceState::Ready,
                WorkspaceState::Failed
            ],
        )?;
        Ok(reserved == 1)
    }

    fn end_setup(&self, tx: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
        let state = match error {
            None => WorkspaceState::Ready,
            Some(_) => WorkspaceState::Failed,
        };
        tx.execute(
            "UPDATE workspaces SET state=?2,error=?3,setup_finished=?4 WHERE id=?1 AND state=?5",
            params![id, state, error, error.is_none(), WorkspaceState::Preparing],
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
