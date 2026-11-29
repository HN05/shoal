//! The approval requests' records, in which no space decides one.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::Write;

use super::Recorded;
use crate::daemon::ApprovalRecords;

impl ApprovalRecords for Recorded {
    fn release_decided_by(&self, _: &Write<'_>, _: &SpaceId) -> Result<Vec<ApprovalRequest>> {
        Ok(Vec::new())
    }
}
