//! The demos' records.
use shoal_agents::daemon::DemoRecords;

use super::AgentRecords;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::demos::Launch;
use shoal_store::Write;

impl DemoRecords for AgentRecords {
    fn record_demo(
        &self,
        tx: &Write<'_>,
        id: &ExecutionId,
        space: &SpaceId,
        launch: &Launch,
    ) -> Result<()> {
        shoal_demos::records::record(tx, id, space, launch)
    }

    fn mark_demo_run(&self, tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
        shoal_demos::records::mark_run(tx, id)
    }

    fn demo_launch(&self, db: &Connection, id: &ExecutionId) -> Result<Option<Launch>> {
        shoal_demos::records::execution_launch(db, id)
    }
}
