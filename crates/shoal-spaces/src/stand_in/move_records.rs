use anyhow::Result;
use shoal_daemon_base::{
    claims::ClaimId,
    operations::{MoveRecords, MoveWorker},
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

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
