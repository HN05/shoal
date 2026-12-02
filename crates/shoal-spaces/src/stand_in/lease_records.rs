//! The records of leases, for the tests that lease nothing.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::HeldLeases;
use shoal_store::Write;
use shoal_store::among::Among;

use crate::daemon::LeaseRecords;

/// Spaces that lease nothing: no simulator waits to be cleaned.
pub(crate) struct Unleased;

impl LeaseRecords for Unleased {
    fn leasing_workspaces(&self, db: &Connection, name: &str) -> Result<Vec<SpaceId>> {
        LeaseRecords::leasing_workspaces(&Absent, db, name)
    }

    fn interrupt_clean_requests(&self, _: &Write<'_>) -> Result<()> {
        Ok(())
    }

    fn held_leases(&self, _: &Connection, _: &Among) -> Result<HashMap<SpaceId, HeldLeases>> {
        Ok(HashMap::new())
    }
}
