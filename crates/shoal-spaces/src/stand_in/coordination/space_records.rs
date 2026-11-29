//! The records of spaces coordination reads: the removals the service
//! holds.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::Write;

use crate::stand_in::Recorded;

/// The removals the service holds.
impl shoal_coordination::daemon::SpaceRecords for Recorded {
    fn require_taking_work(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        self.removing.require_taking_work(db, id)
    }

    fn place_approved_hold(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        shoal_coordination::daemon::SpaceRecords::place_approved_hold(&Absent, tx, request)
    }
}
