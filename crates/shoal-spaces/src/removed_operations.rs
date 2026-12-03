//! The operations on removed spaces' records: where a move between joined
//! machines stands on a side that keeps only a record of the space. On the
//! destination, an import records that it claims the space at the hub
//! before it does. On the source of a removed space's record, a move
//! records that its record goes, and that its arrival is unknown until the
//! hub settles it. A restore of the record reads them first. See
//! `docs/design/moves.md`.
use anyhow::{Result, bail};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::Write;
use shoal_store::operations::{self, OperationId, OperationsTable};
use shoal_store::transitions::Transition;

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

shoal_store::lifecycle! {
    /// An import's claim, which ends with its operation.
    pub ImportSteps(ImportState) in removed_space_operations.state by id: OperationId
    where kind = RemovedOperationKind::Import {}
    schema = crate::SCHEMA;
}

shoal_store::lifecycle! {
    /// The move of a removed space's record.
    pub RecordMoveSteps(RecordMoveState) in removed_space_operations.state by id: OperationId
    where kind = RemovedOperationKind::Move {
        Delivering => Settling;
    }
    schema = crate::SCHEMA;
}

/// The table, whose subjects are the removed spaces' records.
pub enum RemovedOperations {}

impl OperationsTable for RemovedOperations {
    const TABLE: &'static str = "removed_space_operations";
    type Subject = SpaceId;
    type Kind = RemovedOperationKind;
    type Record = RemovedOperationRecord;
}

shoal_store::stored_record! {
    /// The record of an operation on a removed space's record, one variant
    /// by kind.
    pub RemovedOperationRecord(RemovedOperation) in removed_space_operations.record;
    schema = crate::SCHEMA;
    samples = vec![
        RemovedOperation::Import(Import { ticket: "ticket-0".to_owned().into() }),
        RemovedOperation::Move(RecordMove {
            ticket: "ticket-1".to_owned().into(),
            machine: "laptop".to_owned(),
            member: MemberId::from("machine-1"),
        }),
    ];
}

/// Its operation keeps its kind in a column, and its record tells the
/// kinds apart by their fields: only a move names its machine.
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

/// An operation on a removed space's record, as its row holds it.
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

/// The operations on the record of the space `id`, oldest first. Refuses a
/// state its kind lacks.
pub fn of_record(db: &Connection, id: &SpaceId) -> Result<Vec<Pending>> {
    let mut pending = Vec::new();
    for operation in operations::of_subject::<RemovedOperations>(db, id)? {
        let step = match operation.kind {
            RemovedOperationKind::Import => Step::Import(operation.state()?),
            RemovedOperationKind::Move => Step::Move(operation.state()?),
        };
        pending.push(Pending {
            id: operation.id,
            step,
            operation: operation.record,
        });
    }
    Ok(pending)
}

/// Record that the import of the space `id` claims it at the hub with
/// `ticket`, in the transaction that records the space as removed.
pub fn claiming(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    let record = RemovedOperation::Import(Import {
        ticket: ticket.clone(),
    });
    operations::start::<RemovedOperations>(
        tx,
        id,
        RemovedOperationKind::Import,
        &ImportState::Claiming,
        record,
    )?;
    Ok(())
}

/// Record that the record of the space `id` goes where `moved` says.
pub fn delivering(tx: &Write<'_>, id: &SpaceId, moved: &RecordMove) -> Result<()> {
    let record = RemovedOperation::Move(moved.clone());
    operations::start::<RemovedOperations>(
        tx,
        id,
        RemovedOperationKind::Move,
        &RecordMoveState::Delivering,
        record,
    )?;
    Ok(())
}

/// Record that whether the destination claimed the record of the space
/// `id`, which its move `ticket` took, is unknown until the hub settles it.
/// A move settling already stays as it is.
pub fn settling(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(tx, id)? {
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
    for pending in of_record(tx, id)? {
        operations::finish::<RemovedOperations>(tx, pending.id)?;
    }
    Ok(())
}

/// Forget the import of the move `ticket`, whose claim of the space `id`
/// stood, leaving any other operation on its record.
pub fn finish_import(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(tx, id)? {
        let ours = matches!(&pending.operation, RemovedOperation::Import(import) if import.ticket == *ticket);
        if ours {
            operations::finish::<RemovedOperations>(tx, pending.id)?;
        }
    }
    Ok(())
}

/// Whether the move `ticket` still moves the record of the space `id`.
pub fn moves(db: &Connection, id: &SpaceId, ticket: &MoveTicket) -> Result<bool> {
    let mut pending = of_record(db, id)?.into_iter();
    Ok(pending.any(|pending| pending.operation.moves(ticket)))
}

/// Forget the move `ticket` of the record of the space `id`, which ended
/// with the record still here, leaving any other operation on it.
pub fn finish_move(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(tx, id)? {
        if pending.operation.moves(ticket) {
            operations::finish::<RemovedOperations>(tx, pending.id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
