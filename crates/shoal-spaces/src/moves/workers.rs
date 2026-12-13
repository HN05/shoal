use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use shoal_daemon_base::{
    callers::Caller,
    claims::{Claim, ClaimId},
    operations::{MoveWorker, Recorded},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::transfer::{MoveOrder, MoveRecord};
use shoal_store::Write;

use crate::{Spaces, log, spaces::export::records};

pub fn carry_move(
    tx: &Write<'_>,
    claim: ClaimId,
    work: &MoveWorker,
    caller: &SpaceId,
    worker: &str,
) -> Result<()> {
    for space in work.spaces() {
        records::carried_by(tx, space, claim)?;
    }
    match work {
        MoveWorker::Start(_) => Ok(()),
        MoveWorker::AfterTurn(order) => records::started(tx, caller, Some((order, worker))),
        MoveWorker::Finish(record) => {
            ensure!(
                records::read(&tx.state(), &record.space)?.as_ref() == Some(record.as_ref()),
                "the move of {} changed before its worker started",
                record.space
            );
            Ok(())
        }
    }
}

impl Spaces {
    pub(super) async fn spawn_claiming(
        &self,
        order: MoveOrder,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<Option<String>> {
        let Some(claim) = self.claim_move(&order.spaces).await? else {
            return Ok(None);
        };
        let recorded = self
            .operations
            .record_move(MoveWorker::Start(order), claim, caller)
            .await?;
        self.start_move_worker(recorded, env).await.map(Some)
    }

    pub(crate) async fn start_finisher(&self, claim: Claim, record: MoveRecord) -> Result<String> {
        let work = MoveWorker::Finish(Box::new(record));
        let recorded = self
            .operations
            .record_move(work, claim, Caller::root())
            .await?;
        self.start_move_worker(recorded, None).await
    }

    pub(crate) async fn start_move_worker(
        &self,
        recorded: Recorded<'_, Claim>,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<String> {
        let (id, claim) = recorded.start(env).await?;
        self.release_when_ended(claim, id.clone());
        Ok(id)
    }

    fn release_when_ended(&self, claim: Claim, worker: String) {
        let (operations, steps) = (self.operations.clone(), self.move_steps.clone());
        tokio::spawn(async move {
            operations.ended(&worker).await;
            steps.drained(&worker).await;
            if let Err(error) = claim.release().await {
                log!("the claim of the move that worker {worker} ran stays: {error:#}");
            }
        });
    }
}
