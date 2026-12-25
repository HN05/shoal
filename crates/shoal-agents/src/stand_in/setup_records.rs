//! The records of workspaces' setups, which the fixture keeps none of:
//! every setup it reserves is its to run.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::PreparationWait;
use shoal_store::{Read, State, Write};

use super::Recorded;
use crate::daemon::SetupRecords;

impl SetupRecords for Recorded {
    fn reserve_setup(&self, _: &Write<'_>, _: &WorktreeId) -> Result<bool> {
        Ok(true)
    }

    fn end_setup(&self, _: &Write<'_>, _: &WorktreeId, _: Option<&str>) -> Result<()> {
        Ok(())
    }

    fn note_preparation_stopped(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn preparation_runs(&self, _: &State, id: &SpaceId) -> Result<bool> {
        Ok(self.preparing.lock().unwrap().contains(id))
    }

    fn preparation_waits(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<PreparationWait>> {
        Absent.preparation_waits(db, id)
    }
}
