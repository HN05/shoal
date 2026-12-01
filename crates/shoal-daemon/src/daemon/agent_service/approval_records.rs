//! The approval requests spaces make and decide.
use shoal_agents::daemon::ApprovalRecords;

use super::AgentRecords;
use crate::daemon::approvals::{self, ApprovalRequest};
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

impl ApprovalRecords for AgentRecords {
    fn release_decided_by(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Vec<ApprovalRequest>> {
        approvals::release_decided_by(tx, id)
    }

    fn waits_for_decision(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        approvals::waits_for_decision(db, id)
    }
}
