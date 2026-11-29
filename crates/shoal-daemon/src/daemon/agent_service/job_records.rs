//! The CI runner's records.
use shoal_agents::daemon::JobRecords;

use super::AgentRecords;
use crate::daemon::store;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use std::collections::HashSet;

impl JobRecords for AgentRecords {
    fn recorded_job_workspaces(&self, db: &Connection) -> Result<HashSet<SpaceId>> {
        Ok(db
            .prepare("SELECT workspace_id FROM ci_jobs")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn runners_registered(&self, db: &Connection) -> Result<bool> {
        store::exists(db, "SELECT 1 FROM runners", [])
    }
}
