//! Each move is an operation on its space, written before any agent stops, so a
//! daemon restarted during a move finishes it from its state.
use shoal_daemon_base::claims::{self, ClaimId, ClaimKind};
use shoal_store::operation_kinds;
use shoal_store::operations::OperationId;
use shoal_store::{State, Write};
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, move_tickets::MoveTicket};

use crate::refusal::{Reason, Refusal};
use crate::removal::UnsavedWork;
use crate::space_operations::{SpaceOperation, SpaceOperationRecord, SpaceOperations};
use crate::state::SpaceOperationKind;
use crate::time::UnixTime;
use crate::transfer::{
    Carrying, MoveDestination, MoveOrder, MovePhase, MoveRecord, StoppedExecutions,
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::transitions::Transition;

pub mod decide;
pub mod taken;

use decide::{Event, Next};

shoal_store::operation_lifecycle! {
    pub(super) MoveSteps(MovePhase) of SpaceOperations
    where kind = SpaceOperationKind::Move {
        Waiting => Packing;
        Packing => Delivering, Delivered;
        Delivering => Packing, Settling, Delivered;
        Settling => Delivered;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredMove {
    pub destination: MoveDestination,
    pub ticket: MoveTicket,
    pub carrying: Carrying,
    pub unsaved: UnsavedWork,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checkpoints: BTreeMap<SpaceId, CheckpointNumber>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub saved_before: StoppedExecutions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_until: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_turn: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingMove {
    pub order: MoveOrder,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

impl StoredMove {
    fn of(record: &MoveRecord) -> Self {
        Self {
            destination: record.destination.clone(),
            ticket: record.ticket.clone(),
            carrying: record.carrying.clone(),
            unsaved: record.unsaved.clone(),
            checkpoints: record.checkpoints.clone(),
            saved_before: record.saved_before.clone(),
            held_until: None,
            after_turn: false,
        }
    }
}

struct Recorded {
    id: OperationId,
    phase: MovePhase,
    stored: StoredMove,
    record: MoveRecord,
}

/// The spaces the move records stopped work of stay stopped here until it ends.
pub fn insert(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    if recorded(&tx.state(), &record.space)?.is_some() {
        let message = "another move of this space is recorded; Shoal finishes it first";
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    let id = match waiting(&tx.state(), &record.space)? {
        Some((id, _)) => take_waiting(tx, id, record)?,
        None => {
            let stored = SpaceOperation::Move(Box::new(StoredMove::of(record)));
            let (space, kind) = (&record.space, SpaceOperationKind::Move);
            SpaceOperations::start(tx, space, kind, record.phase, stored)
        }
    };
    if let Some(claim) =
        claims::records::holder(&tx.state(), ClaimKind::OperationStep, record.space.as_str())
    {
        SpaceOperations::claim(tx, id, claim.into())?;
    }
    for space in std::iter::once(&record.space).chain(record.saved_before.keys()) {
        taken::take(tx, space, id);
    }
    Ok(())
}

pub(super) fn packed(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    let event = Event::Packed(record.phase);
    let changed = change(
        tx,
        (&record.space, Some(&record.ticket)),
        &event,
        |stored| {
            stored.checkpoints = record.checkpoints.clone();
        },
    )?;
    ensure_changed(changed)
}

pub(super) fn delivered(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    let delivered = change(tx, (space, Some(ticket)), &Event::Delivered, |_| {})?;
    ensure_changed(delivered)
}

pub(super) fn unread(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    ensure_changed(change(tx, (space, Some(ticket)), &Event::Unread, |_| {})?)
}

pub(crate) fn carried_by(tx: &Write<'_>, space: &SpaceId, claim: ClaimId) -> Result<()> {
    let state = tx.state();
    let operations = operation_kinds::of_subject::<SpaceOperations>(&state, space).into_iter();
    let mut moves = operations.filter(|operation| operation.kind == SpaceOperationKind::Move);
    if let Some(operation) = moves.next() {
        SpaceOperations::claim(tx, operation.id, claim.into())?;
    }
    Ok(())
}

pub(crate) fn settling(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    let settling = change(tx, (space, Some(ticket)), &Event::ArrivalUnknown, |_| {})?;
    ensure_changed(settling)
}

pub(super) fn read_whole(
    tx: &Write<'_>,
    space: &SpaceId,
    ticket: &MoveTicket,
    until: UnixTime,
) -> Result<()> {
    change(tx, (space, Some(ticket)), &Event::ReadWhole, |stored| {
        stored.held_until = Some(until);
    })?;
    Ok(())
}

pub(crate) fn hold_until(tx: &Write<'_>, space: &SpaceId, until: UnixTime) -> Result<()> {
    let Some(recorded) = recorded(&tx.state(), space)? else {
        return Ok(());
    };
    let stored = StoredMove {
        held_until: Some(until),
        ..recorded.stored
    };
    SpaceOperations::rewrite(tx, recorded.id, SpaceOperation::Move(Box::new(stored)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forgotten {
    Ended { after_turn: bool },
    Absent,
    Replaced,
}

pub(crate) fn forget(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<Forgotten> {
    let Some(recorded) = recorded(&tx.state(), space)? else {
        return Ok(Forgotten::Absent);
    };
    if recorded.record.ticket != *ticket {
        return Ok(Forgotten::Replaced);
    }
    end(tx, recorded.id);
    Ok(Forgotten::Ended {
        after_turn: recorded.stored.after_turn,
    })
}

fn take_waiting(tx: &Write<'_>, id: OperationId, record: &MoveRecord) -> Result<OperationId> {
    let from = [MovePhase::Waiting];
    match MoveSteps::transition(tx, &id, &from, MovePhase::Packing)? {
        Transition::Moved => {}
        other => bail!("the waiting move of this space is {other:?}"),
    }
    let stored = StoredMove {
        after_turn: true,
        ..StoredMove::of(record)
    };
    SpaceOperations::rewrite(tx, id, SpaceOperation::Move(Box::new(stored)))?;
    Ok(id)
}

pub fn wait(tx: &Write<'_>, mover: &SpaceId, order: MoveOrder) -> Result<()> {
    if recorded(&tx.state(), mover)?.is_some() {
        let message = "a move of this space is under way; Shoal finishes it first";
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    let waiting_move = SpaceOperation::Waiting(Box::new(WaitingMove {
        order,
        worker: None,
    }));
    match waiting(&tx.state(), mover)? {
        Some((id, _)) => SpaceOperations::rewrite(tx, id, waiting_move),
        None => {
            let (kind, state) = (SpaceOperationKind::Move, MovePhase::Waiting);
            SpaceOperations::start(tx, mover, kind, state, waiting_move);
            Ok(())
        }
    }
}

pub fn started(
    tx: &Write<'_>,
    mover: &SpaceId,
    assignment: Option<(&MoveOrder, &str)>,
) -> Result<()> {
    let Some((id, mut waiting_move)) = waiting(&tx.state(), mover)? else {
        bail!("no move of space {mover} waits");
    };
    waiting_move.worker = match assignment {
        Some((order, worker)) if waiting_move.worker.is_none() && &waiting_move.order == order => {
            Some(worker.to_owned())
        }
        Some(_) => bail!("the waiting move of space {mover} changed before its worker started"),
        None => None,
    };
    let record = SpaceOperation::Waiting(Box::new(waiting_move));
    SpaceOperations::rewrite(tx, id, record)
}

pub fn all_waiting(state: &State) -> Vec<(SpaceId, WaitingMove)> {
    let moves = operation_kinds::of_kind::<SpaceOperations>(state, SpaceOperationKind::Move);
    let mut found = Vec::new();
    for operation in moves {
        if let SpaceOperation::Waiting(waiting_move) = &operation.record {
            found.push((operation.subject.clone(), (**waiting_move).clone()));
        }
    }
    found
}

pub(crate) fn forget_untaken(
    tx: &Write<'_>,
    mover: &SpaceId,
    expected: &WaitingMove,
) -> Result<bool> {
    match waiting(&tx.state(), mover)? {
        Some((id, waiting_move)) if &waiting_move == expected => {
            end(tx, id);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn waiting(state: &State, mover: &SpaceId) -> Result<Option<(OperationId, WaitingMove)>> {
    for operation in operation_kinds::of_subject::<SpaceOperations>(state, mover) {
        if let SpaceOperation::Waiting(waiting_move) = &operation.record {
            return Ok(Some((operation.id, (**waiting_move).clone())));
        }
    }
    Ok(None)
}

/// The move's removal cascades to the spaces it takes only once the transaction
/// commits.
fn end(tx: &Write<'_>, id: OperationId) {
    taken::release(tx, id);
    SpaceOperations::finish(tx, id);
}

fn change(
    tx: &Write<'_>,
    (space, ticket): (&SpaceId, Option<&MoveTicket>),
    event: &Event,
    edit: impl FnOnce(&mut StoredMove),
) -> Result<Option<Result<(), MovePhase>>> {
    let Some(recorded) = recorded(&tx.state(), space)? else {
        return Ok(None);
    };
    if ticket.is_some_and(|ticket| *ticket != recorded.record.ticket) {
        return Ok(None);
    }
    match decide::decide(recorded.phase, event) {
        Next::Stay => {}
        Next::Refuse => return Ok(Some(Err(recorded.phase))),
        Next::Move(to) => match MoveSteps::transition(tx, &recorded.id, &[recorded.phase], to)? {
            Transition::Moved => {}
            Transition::Stale(phase) => return Ok(Some(Err(phase))),
            Transition::Gone => return Ok(None),
        },
    }
    let mut stored = recorded.stored;
    edit(&mut stored);
    let stored = SpaceOperation::Move(Box::new(stored));
    SpaceOperations::rewrite(tx, recorded.id, stored)?;
    Ok(Some(Ok(())))
}

fn ensure_changed(changed: Option<Result<(), MovePhase>>) -> Result<()> {
    match changed {
        Some(Ok(())) => Ok(()),
        Some(Err(phase)) => bail!("the move of this space is {phase} already"),
        None => bail!("the move of this space ended meanwhile"),
    }
}

pub fn read(state: &State, space: &SpaceId) -> Result<Option<MoveRecord>> {
    Ok(recorded(state, space)?.map(|recorded| recorded.record))
}

pub fn carrying_phases(state: &State, spaces: &[SpaceId]) -> Result<HashMap<SpaceId, MovePhase>> {
    let mut phases = HashMap::new();
    for space in spaces {
        for id in taken::moves_of(state, space) {
            if let Some(operation) = operation_kinds::get::<SpaceOperations>(state, id) {
                phases.insert(space.clone(), operation.state()?);
            }
        }
    }
    Ok(phases)
}

pub fn all(state: &State) -> Result<Vec<MoveRecord>> {
    let under_way = under_way(state)?.into_iter();
    Ok(under_way.map(|recorded| recorded.record).collect())
}

pub(super) fn held_after(state: &State, now: UnixTime) -> Result<HashSet<SpaceId>> {
    let mut held = HashSet::new();
    for recorded in under_way(state)? {
        let (destination, until) = (&recorded.record.destination, recorded.stored.held_until);
        if decide::waits_for_reader(destination, until, now) {
            held.insert(recorded.record.space);
        }
    }
    Ok(held)
}

fn under_way(state: &State) -> Result<Vec<Recorded>> {
    let moves = operation_kinds::of_kind::<SpaceOperations>(state, SpaceOperationKind::Move);
    let under_way = moves.into_iter().filter(|operation| !waits(operation));
    under_way.map(read_operation).collect()
}

fn recorded(state: &State, space: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operation_kinds::of_subject::<SpaceOperations>(state, space).into_iter();
    let mut moves = operations
        .filter(|operation| operation.kind == SpaceOperationKind::Move && !waits(operation));
    moves.next().map(read_operation).transpose()
}

fn waits(operation: &SpaceOperationRecord) -> bool {
    matches!(operation.record, SpaceOperation::Waiting(_))
}

fn read_operation(operation: &SpaceOperationRecord) -> Result<Recorded> {
    let phase: MovePhase = operation.state()?;
    let id = operation.id;
    let SpaceOperation::Move(stored) = &operation.record else {
        bail!("the record of move {id} is no move's under way");
    };
    let stored = (**stored).clone();
    let record = MoveRecord {
        space: operation.subject.clone(),
        destination: stored.destination.clone(),
        ticket: stored.ticket.clone(),
        carrying: stored.carrying.clone(),
        unsaved: stored.unsaved.clone(),
        phase,
        checkpoints: stored.checkpoints.clone(),
        saved_before: stored.saved_before.clone(),
    };
    Ok(Recorded {
        id,
        phase,
        stored,
        record,
    })
}

#[cfg(test)]
pub(crate) mod tests;
