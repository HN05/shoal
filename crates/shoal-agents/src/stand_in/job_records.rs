//! The CI runner's records: the workspaces a test records a job running in.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::JobRecords;

impl JobRecords for Recorded {
    fn recorded_job_workspaces(&self, _: &Connection) -> Result<HashSet<SpaceId>> {
        Ok(self.job_workspaces.lock().unwrap().clone())
    }

    fn runners_registered(&self, state: &shoal_store::State) -> bool {
        Absent.runners_registered(state)
    }
}
