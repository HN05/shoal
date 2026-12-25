//! The records of workspaces' setups and preparations.
use shoal_agents::daemon::SetupRecords;

use super::AgentRecords;
use crate::{
    daemon::{starts, workspace},
    model::PreparationWait,
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::{Read, State, Write};

impl SetupRecords for AgentRecords {
    fn reserve_setup(&self, tx: &Write<'_>, id: &WorktreeId) -> Result<bool> {
        workspace::setup::reserve(tx, id)
    }

    fn end_setup(&self, tx: &Write<'_>, id: &WorktreeId, error: Option<&str>) -> Result<()> {
        workspace::setup::end(tx, id, error)
    }

    fn preparation_waits(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<PreparationWait>> {
        Ok(workspace::preparation_waits(db.state(), id))
    }

    fn preparation_runs(&self, state: &State, id: &SpaceId) -> Result<bool> {
        shoal_spaces::preparations::under_way(state, id)
    }

    fn note_preparation_stopped(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        starts::note_stopped(db, id)
    }
}
