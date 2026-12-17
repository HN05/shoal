use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::{
        MoveRecords, MoveWorker, PreparationRecords, PullOpeningRecords, PushRecords, Records,
        RevertRecords,
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::{Write, operations::OperationId};

struct WorkerRecords;

pub(super) fn records() -> Records {
    Records {
        moves: Arc::new(WorkerRecords),
        preparations: Arc::new(WorkerRecords),
        pushes: Arc::new(WorkerRecords),
        reverts: Arc::new(WorkerRecords),
        pull_openings: Arc::new(WorkerRecords),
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

impl PullOpeningRecords for WorkerRecords {
    fn assign_pull_opening(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        shoal_links::operations::assign_pull_opening(tx, id, claim, worker)
    }
}

impl PreparationRecords for WorkerRecords {
    fn assign_preparation(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        shoal_spaces::preparations::assign(tx, id, claim, worker)
    }
}

impl MoveRecords for WorkerRecords {
    fn carry_move(
        &self,
        tx: &Write<'_>,
        claim: ClaimId,
        work: &MoveWorker,
        caller: &SpaceId,
        worker: &str,
    ) -> Result<()> {
        shoal_spaces::moves::carry_move(tx, claim, work, caller, worker)
    }
}
