//! The operations on removed spaces' records: where a move between joined
//! machines stands on a side that keeps only a record of the space. On the
//! destination, an import records that it claims the space at the hub
//! before it does. On the source of a removed space's record, a move
//! records that its record goes, and that its arrival is unknown until the
//! hub settles it. A restore of the record reads them first. See
//! `docs/design/moves.md`.
use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::operation_kinds::{self, StoredOperation};
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

shoal_states::states! {
    /// What an operation on a removed space's record does.
    RemovedOperationKind {
        /// An import that claims the space at the hub, on the destination.
        Import => "import",
        /// A move of the record to a joined machine, on its source.
        Move => "move",
    }
}

shoal_states::states! {
    /// Where an import's claim of its space stands.
    ImportState {
        /// The import recorded the space as removed and claims it at the
        /// hub. A claim whose answer never came leaves it here.
        Claiming => "claiming",
    }
}

shoal_states::states! {
    /// Where the move of a removed space's record stands on its source.
    RecordMoveState {
        /// The record goes to the destination, which may claim it.
        Delivering => "delivering",
        /// Whether the destination claimed it is unknown, until the hub
        /// settles the move.
        Settling => "settling",
    }
}

shoal_store::operations_kind! {
    /// The operations on removed spaces' records, each of which goes with
    /// its record.
    pub RemovedOperations(SpaceId, RemovedOperationKind, RemovedOperation)
        kind removed_space_operations;
    subjects = kind(shoal_store::removed_spaces::RemovedSpaceKind);
    schema = crate::SCHEMA;
    writer = RemovedOperationWriter;
    samples = tests::operations();
}

shoal_store::operation_lifecycle! {
    /// An import's claim, which ends with its operation.
    pub ImportSteps(ImportState) of RemovedOperations
    where kind = RemovedOperationKind::Import {}
}

shoal_store::operation_lifecycle! {
    /// The move of a removed space's record.
    pub RecordMoveSteps(RecordMoveState) of RemovedOperations
    where kind = RemovedOperationKind::Move {
        Delivering => Settling;
    }
}

/// An operation on a removed space's record, as its kind holds it.
pub type RemovedOperationRecord = StoredOperation<SpaceId, RemovedOperationKind, RemovedOperation>;

/// Its operation keeps its kind beside it, and its record tells the kinds
/// apart by their fields: only a move names its machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RemovedOperation {
    Move(RecordMove),
    Import(Import),
}

impl RemovedOperation {
    /// Whether it is the source's side of the move `ticket`.
    fn moves(&self, ticket: &MoveTicket) -> bool {
        matches!(self, Self::Move(moved) if moved.ticket == *ticket)
    }
}

/// An import's claim carries the ticket of the move that brought it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Import {
    pub ticket: MoveTicket,
}

/// A record's move to the joined machine `member`, named `machine` when it
/// started, whose claims there carry `ticket`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordMove {
    pub ticket: MoveTicket,
    pub machine: String,
    pub member: MemberId,
}

/// An operation on a removed space's record, with where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: OperationId,
    pub step: Step,
    pub operation: RemovedOperation,
}

/// Where an operation on a removed space's record stands, by its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Import(ImportState),
    Move(RecordMoveState),
}

pub fn settled(state: &State, id: &SpaceId) -> bool {
    operation_kinds::of_subject::<RemovedOperations>(state, id).is_empty()
}

/// The operations on the record of the space `id`, oldest first. Refuses a
/// state its kind lacks.
pub fn of_record(state: &State, id: &SpaceId) -> Result<Vec<Pending>> {
    let mut pending = Vec::new();
    for operation in operation_kinds::of_subject::<RemovedOperations>(state, id) {
        let step = match operation.kind {
            RemovedOperationKind::Import => Step::Import(operation.state()?),
            RemovedOperationKind::Move => Step::Move(operation.state()?),
        };
        pending.push(Pending {
            id: operation.id,
            step,
            operation: operation.record.clone(),
        });
    }
    Ok(pending)
}

/// Record that the import of the space `id` claims it at the hub with
/// `ticket`, in the transaction that records the space as removed.
pub fn claiming(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) {
    let record = RemovedOperation::Import(Import {
        ticket: ticket.clone(),
    });
    let (kind, state) = (RemovedOperationKind::Import, ImportState::Claiming);
    RemovedOperations::start(tx, id, kind, state, record);
}

/// Record that the record of the space `id` goes where `moved` says.
pub fn delivering(tx: &Write<'_>, id: &SpaceId, moved: &RecordMove) {
    let record = RemovedOperation::Move(moved.clone());
    let (kind, state) = (RemovedOperationKind::Move, RecordMoveState::Delivering);
    RemovedOperations::start(tx, id, kind, state, record);
}

/// Record that whether the destination claimed the record of the space
/// `id`, which its move `ticket` took, is unknown until the hub settles it.
/// A move settling already stays as it is.
pub fn settling(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        if let (Step::Move(_), true) = (pending.step, pending.operation.moves(ticket)) {
            let (from, to) = ([RecordMoveState::Delivering], RecordMoveState::Settling);
            match RecordMoveSteps::transition(tx, &pending.id, &from, to)? {
                Transition::Moved | Transition::Stale(RecordMoveState::Settling) => {}
                other => bail!("the move of the record of {id} is {other:?}"),
            }
        }
    }
    Ok(())
}

/// Forget the operations on the record of the space `id`, which ended
/// with the record still here.
pub fn finish(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        RemovedOperations::finish(tx, pending.id);
    }
    Ok(())
}

/// Forget the import of the move `ticket`, whose claim of the space `id`
/// stood, leaving any other operation on its record.
pub fn finish_import(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        let ours = matches!(&pending.operation, RemovedOperation::Import(import) if import.ticket == *ticket);
        if ours {
            RemovedOperations::finish(tx, pending.id);
        }
    }
    Ok(())
}

/// Whether the move `ticket` still moves the record of the space `id`.
pub fn moves(state: &State, id: &SpaceId, ticket: &MoveTicket) -> Result<bool> {
    let mut pending = of_record(state, id)?.into_iter();
    Ok(pending.any(|pending| pending.operation.moves(ticket)))
}

/// Forget the move `ticket` of the record of the space `id`, which ended
/// with the record still here, leaving any other operation on it.
pub fn finish_move(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        if pending.operation.moves(ticket) {
            RemovedOperations::finish(tx, pending.id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
