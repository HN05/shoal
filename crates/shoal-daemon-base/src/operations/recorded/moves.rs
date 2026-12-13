use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::{
    protocol::operations::{OperationKind, OperationSpec},
    transfer::{MoveOrder, MoveRecord},
};
use shoal_store::Write;

use super::{Operations, Recorded};
use crate::{
    callers::Caller,
    claims::{self, Claim, ClaimId, ClaimKind, Wanted},
};

#[interface]
pub trait MoveRecords: Send + Sync {
    fn carry_move(
        &self,
        tx: &Write<'_>,
        claim: ClaimId,
        work: &MoveWorker,
        caller: &SpaceId,
        worker: &str,
    ) -> Result<()>;
}

pub enum MoveWorker {
    Start(MoveOrder),
    AfterTurn(MoveOrder),
    Finish(Box<MoveRecord>),
}

impl MoveWorker {
    pub fn spaces(&self) -> &[SpaceId] {
        match self {
            Self::Start(order) | Self::AfterTurn(order) => &order.spaces,
            Self::Finish(record) => std::slice::from_ref(&record.space),
        }
    }

    fn spec(self) -> OperationSpec {
        match self {
            Self::Start(order) | Self::AfterTurn(order) => OperationSpec::Move {
                order: Box::new(order),
            },
            Self::Finish(record) => OperationSpec::FinishMove { record },
        }
    }
}

impl Operations {
    pub async fn record_move<'a>(
        self: &'a Arc<Self>,
        work: MoveWorker,
        claim: Claim,
        caller: &'a Caller,
    ) -> Result<Recorded<'a, Claim>> {
        let first = work
            .spaces()
            .first()
            .context("a move takes at least one space")?;
        let kind = match work {
            MoveWorker::Start(_) | MoveWorker::AfterTurn(_) => OperationKind::Move,
            MoveWorker::Finish(_) => OperationKind::FinishMove,
        };
        let reservation = self.reserve(first.clone(), kind, caller);
        let worker = reservation.id().to_owned();
        let carrier = claim.id();
        let mover = caller.space_id.clone();
        let records = self.records.moves.clone();
        let spec = self
            .store
            .write(move |tx| {
                let wanted = Wanted::exclusive(
                    ClaimKind::OperationStep,
                    work.spaces().iter().map(SpaceId::as_str),
                );
                ensure!(
                    claims::records::matches(&tx.state(), carrier, &wanted),
                    "the worker does not hold the claim for these spaces"
                );
                records.carry_move(tx, carrier, &work, &mover, &worker)?;
                Ok(work.spec())
            })
            .await?;
        Ok(Recorded {
            reservation,
            spec,
            claim,
        })
    }
}
