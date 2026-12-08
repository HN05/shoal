//! The approval requests spaces make and decide.
use shoal_agents::daemon::ApprovalRecords;

use super::AgentRecords;
use crate::daemon::approvals::{self, Released};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, Write};

impl ApprovalRecords for AgentRecords {
    fn release_decided_by(&self, tx: &Write<'_>, id: &SpaceId) -> Result<Released> {
        approvals::release_decided_by(tx, id)
    }

    fn waits_for_decision(&self, read: &Read<'_>, id: &SpaceId) -> Result<bool> {
        approvals::waits_for_decision(read, id)
    }
}
