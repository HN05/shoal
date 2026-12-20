use anyhow::Result;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::{MergeRecords, MoveRecords, MoveWorker, PreparationRecords, UnmergeRecords},
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Write, operations::OperationId};

pub(super) struct WorkerRecords;

impl MoveRecords for WorkerRecords {
    fn carry_move(
        &self,
        tx: &Write<'_>,
        claim: ClaimId,
        work: &MoveWorker,
        caller: &SpaceId,
        worker: &str,
    ) -> Result<()> {
        crate::moves::carry_move(tx, claim, work, caller, worker)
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
        crate::preparations::assign(tx, id, claim, worker)
    }
}

impl MergeRecords for WorkerRecords {
    fn assign_merge(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        crate::merges::assign(tx, id, claim, worker)
    }
}

impl UnmergeRecords for WorkerRecords {
    fn assign_unmerge(
        &self,
        tx: &Write<'_>,
        id: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        crate::unmerges::assign(tx, id, claim, worker)
    }
}
