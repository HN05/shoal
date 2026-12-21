use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_store::operation_kinds::{self, StoredOperation};
use shoal_store::operations::OperationId;
use shoal_store::transitions::Transition;
use shoal_store::{State, Write};

shoal_states::states! {
    RemovedOperationKind {
        Import => "import",
        Move => "move",
    }
}

shoal_states::states! {
    ImportState {
        /// A claim whose answer never came leaves the import here.
        Claiming => "claiming",
    }
}

shoal_states::states! {
    RecordMoveState {
        Delivering => "delivering",
        /// Whether the destination claimed the record is unknown until the hub
        /// settles the move.
        Settling => "settling",
    }
}

shoal_store::operations_kind! {
    pub RemovedOperations(SpaceId, RemovedOperationKind, RemovedOperation)
        kind removed_space_operations;
    subjects = kind(shoal_store::removed_spaces::RemovedSpaceKind);
    schema = crate::SCHEMA;
    writer = RemovedOperationWriter;
    samples = tests::operations();
}

shoal_store::operation_lifecycle! {
    pub ImportSteps(ImportState) of RemovedOperations
    where kind = RemovedOperationKind::Import {}
}

shoal_store::operation_lifecycle! {
    pub RecordMoveSteps(RecordMoveState) of RemovedOperations
    where kind = RemovedOperationKind::Move {
        Delivering => Settling;
    }
}

pub type RemovedOperationRecord = StoredOperation<SpaceId, RemovedOperationKind, RemovedOperation>;

/// The record tells the kinds apart by their fields: only a move names its
/// machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RemovedOperation {
    Move(RecordMove),
    Import(Import),
}

impl RemovedOperation {
    fn moves(&self, ticket: &MoveTicket) -> bool {
        matches!(self, Self::Move(moved) if moved.ticket == *ticket)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Import {
    pub ticket: MoveTicket,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecordMove {
    pub ticket: MoveTicket,
    pub machine: String,
    pub member: MemberId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub id: OperationId,
    pub step: Step,
    pub operation: RemovedOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Import(ImportState),
    Move(RecordMoveState),
}

pub fn settled(state: &State, id: &SpaceId) -> bool {
    operation_kinds::of_subject::<RemovedOperations>(state, id).is_empty()
}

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

pub fn claiming(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) {
    let record = RemovedOperation::Import(Import {
        ticket: ticket.clone(),
    });
    let (kind, state) = (RemovedOperationKind::Import, ImportState::Claiming);
    RemovedOperations::start(tx, id, kind, state, record);
}

pub fn delivering(tx: &Write<'_>, id: &SpaceId, moved: &RecordMove) {
    let record = RemovedOperation::Move(moved.clone());
    let (kind, state) = (RemovedOperationKind::Move, RecordMoveState::Delivering);
    RemovedOperations::start(tx, id, kind, state, record);
}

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

pub fn finish(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        RemovedOperations::finish(tx, pending.id);
    }
    Ok(())
}

pub fn finish_import(tx: &Write<'_>, id: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    for pending in of_record(&tx.state(), id)? {
        let ours = matches!(&pending.operation, RemovedOperation::Import(import) if import.ticket == *ticket);
        if ours {
            RemovedOperations::finish(tx, pending.id);
        }
    }
    Ok(())
}

pub fn moves(state: &State, id: &SpaceId, ticket: &MoveTicket) -> Result<bool> {
    let mut pending = of_record(state, id)?.into_iter();
    Ok(pending.any(|pending| pending.operation.moves(ticket)))
}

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
