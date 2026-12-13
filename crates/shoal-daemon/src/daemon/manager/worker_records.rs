use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::{PushRecords, Records, RevertRecords},
};
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::{Write, operations::OperationId};

struct WorkerRecords;

pub(super) fn records() -> Records {
    Records {
        pushes: Arc::new(WorkerRecords),
        reverts: Arc::new(WorkerRecords),
    }
}

impl PushRecords for WorkerRecords {
    fn save_proposal(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        shoal_coordination::approvals::proposals::save(tx, request)
    }
}

impl RevertRecords for WorkerRecords {
    fn assign_revert(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        shoal_links::operations::assign_revert(tx, id, claim, worker)
    }
}
