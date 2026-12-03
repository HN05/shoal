//! What a move between joined machines left on a removed space's record,
//! which its restore settles at the hub first: an import whose claim's
//! answer never came, or a move of the record whose arrival is unknown.
//! Either way the space may be the other machine's, so the record opens
//! only once the hub says it is this one's. See `docs/design/moves.md`.
use crate::Spaces;
use crate::daemon::{ClaimFailure, Daemon};
use crate::refusal::{Reason, Refusal};
use crate::removed_operations::{self, Pending, RemovedOperation, RemovedOperations};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationId;

/// Which machine the hub says has the space a move took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Holder {
    /// This machine's claim stood, or the destination never claimed it.
    Here,
    /// The machine it moved from kept it, or the destination claimed it.
    There,
    /// The hub could not say, for this error.
    Unknown(String),
}

/// What a restore does with the record once the hub answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Settled {
    /// The record is this machine's, and opens.
    Opens,
    /// The space is the other machine's, so the record goes, for this
    /// reason.
    Goes(String),
    /// The restore waits for the hub, for this reason.
    Waits(String),
}

/// How the restore of a record that `operation` holds goes, once the hub
/// said `holder` has its space.
pub(super) fn settled(operation: &RemovedOperation, holder: Holder) -> Settled {
    match (operation, holder) {
        (_, Holder::Here) => Settled::Opens,
        (RemovedOperation::Import(_), Holder::There) => Settled::Goes(
            "the hub refused this machine's claim of it, so it stays on the machine it moved from"
                .to_owned(),
        ),
        (RemovedOperation::Move(moved), Holder::There) => Settled::Goes(format!(
            "machine {} claimed it, so it continues there",
            moved.machine
        )),
        (RemovedOperation::Import(_), Holder::Unknown(error)) => Settled::Waits(format!(
            "the hub cannot say whether this machine's claim of it stood, so it waits here: {error}"
        )),
        (RemovedOperation::Move(moved), Holder::Unknown(error)) => Settled::Waits(format!(
            "the hub cannot say whether machine {} claimed it, so it waits here: {error}",
            moved.machine
        )),
    }
}

impl Spaces {
    /// Settles at the hub each operation a move left on the record of the
    /// space `id`, refusing the restore while the space may be another
    /// machine's. Forgets the record once the hub says it is. The caller
    /// holds the record's claim.
    pub(crate) async fn settle_record_moves(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<()> {
        let space = id.clone();
        let pending = (self.store)
            .read(move |db| removed_operations::of_record(db, &space))
            .await?;
        for pending in pending {
            let holder = self.ask_holder(daemon, id, &pending).await;
            match settled(&pending.operation, holder) {
                Settled::Opens => self.settled_here(pending.id).await?,
                Settled::Goes(reason) => {
                    self.forget_unclaimed(id).await;
                    return Err(Refusal::new(Reason::NotFound, reason).into());
                }
                Settled::Waits(reason) => {
                    return Err(Refusal::new(Reason::MoveInProgress, reason).into());
                }
            }
        }
        Ok(())
    }

    /// The operation `operation` on a record ends, since the hub says its
    /// space is this machine's.
    async fn settled_here(&self, operation: OperationId) -> Result<()> {
        (self.store)
            .write(move |tx| shoal_store::operations::finish::<RemovedOperations>(tx, operation))
            .await
    }

    /// Asks the hub again: an import claims the space again with its
    /// ticket, and a move of the record settles it, so the hub's answer
    /// holds from then on.
    async fn ask_holder(&self, daemon: &dyn Daemon, id: &SpaceId, pending: &Pending) -> Holder {
        match &pending.operation {
            RemovedOperation::Import(import) => {
                match daemon.claims().claim_moved(id, &import.ticket).await {
                    Ok(()) => Holder::Here,
                    Err(ClaimFailure::Refused(_)) => Holder::There,
                    Err(ClaimFailure::Unreachable(error) | ClaimFailure::Unknown(error)) => {
                        Holder::Unknown(format!("{error:#}"))
                    }
                }
            }
            RemovedOperation::Move(moved) => {
                let settling = async {
                    let (machine, _) = daemon.machines().named_machine(&moved.machine).await?;
                    daemon
                        .claims()
                        .settle_move(id, &machine.id, &moved.ticket)
                        .await
                };
                match settling.await {
                    Ok(true) => Holder::There,
                    Ok(false) => Holder::Here,
                    Err(error) => Holder::Unknown(format!("{error:#}")),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
