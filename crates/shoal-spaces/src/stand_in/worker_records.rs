use anyhow::Result;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::{MoveRecords, MoveWorker, PreparationRecords},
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
