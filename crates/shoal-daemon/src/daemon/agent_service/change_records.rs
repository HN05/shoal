//! The records of the commands agents run.
use shoal_agents::daemon::ChangeRecords;

use super::AgentRecords;
use crate::daemon::changes;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

impl ChangeRecords for AgentRecords {
    fn end_commands(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        changes::baselines::end_commands(tx, id)
    }
}
