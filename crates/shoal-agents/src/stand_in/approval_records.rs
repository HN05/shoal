//! The approval requests' records, in which no space decides one and
//! the spaces a test names wait for a decision.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::Released;
use shoal_store::{Read, Write};

use super::Recorded;
use crate::daemon::ApprovalRecords;

impl ApprovalRecords for Recorded {
    fn release_decided_by(&self, _: &Write<'_>, _: &SpaceId) -> Result<Released> {
        Ok(Released {
            above: SpaceId::root(),
            requests: Vec::new(),
        })
    }

    fn waits_for_decision(&self, _: &Read<'_>, id: &SpaceId) -> Result<bool> {
        Ok(self.pending_requests.lock().unwrap().contains(id))
    }
}
