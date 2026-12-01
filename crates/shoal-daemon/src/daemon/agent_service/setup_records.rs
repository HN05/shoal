//! The records of workspaces' setups and preparations.
use shoal_agents::daemon::SetupRecords;

use super::AgentRecords;
use crate::{
    daemon::{starts, workspace},
    model::PreparationWait,
};
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

impl SetupRecords for AgentRecords {
    fn reserve_setup(&self, tx: &Write<'_>, id: &SpaceId) -> Result<bool> {
        workspace::setup::reserve(tx, id)
    }

    fn end_setup(&self, tx: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
        workspace::setup::end(tx, id, error)
    }

    fn preparation_waits(&self, db: &Connection, id: &SpaceId) -> Result<Option<PreparationWait>> {
        workspace::preparation_waits(db, id)
    }

    fn note_preparation_stopped(&self, db: &Write<'_>, id: &SpaceId) -> Result<()> {
        starts::note_stopped(db, id)
    }
}
