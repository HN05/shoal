//! The demos' records, which hold no demo.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::demos::Launch;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::DemoRecords;

impl DemoRecords for Recorded {
    fn mark_demo_run(&self, _: &Write<'_>, _: &ExecutionId) -> Result<()> {
        Ok(())
    }

    fn demo_launch(&self, _: &Connection, _: &ExecutionId) -> Result<Option<Launch>> {
        Ok(None)
    }

    fn record_demo(
        &self,
        tx: &Write<'_>,
        id: &ExecutionId,
        space: &SpaceId,
        launch: &shoal_protocol::demos::Launch,
    ) -> Result<()> {
        Absent.record_demo(tx, id, space, launch)
    }
}
