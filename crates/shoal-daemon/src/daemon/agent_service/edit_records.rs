//! The records of the commands agents run.
use shoal_agents::daemon::EditRecords;

use super::AgentRecords;
use crate::daemon::edits;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

impl EditRecords for AgentRecords {
    fn end_commands(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        edits::baselines::end_commands(tx, id)
    }
}
