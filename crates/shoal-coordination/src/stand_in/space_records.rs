//! The spaces' records in the fixture's store.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::SpaceRecords;

impl SpaceRecords for Recorded {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        shoal_store::require_ready_space(db.state(), id)
    }

    fn place_approved_hold(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        Absent.place_approved_hold(tx, request)
    }
}
