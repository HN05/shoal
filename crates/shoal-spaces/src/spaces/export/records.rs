//! The records of moves in progress: each an operation on its space,
//! written before any agent stops, so a daemon restarted during a move
//! finishes it from its state. The spaces a move takes are records of
//! their own.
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
    /// How far a recorded move got.
    pub(super) MoveSteps(MovePhase) of SpaceOperations
    where kind = SpaceOperationKind::Move {
        Waiting => Packing;
        Packing => Delivering, Delivered;
        Delivering => Packing, Settling, Delivered;
        Settling => Delivered;
    }
}

/// What a move's operation keeps besides its space and state.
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
    /// Until when the package waits for the joined machine that started
    /// the move to read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_until: Option<UnixTime>,
    /// The move waited for the turn of its space's agent, which asked for
    /// it and hears why its space stays here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_turn: bool,
}

/// A move that waits for the turn of the agent of its space, which asked
/// for it, with the worker that runs it once it started.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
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

/// A move as its operation holds it.
struct Recorded {
    id: OperationId,
    phase: MovePhase,
    stored: StoredMove,
    record: MoveRecord,
}

/// A move that waited for its agent's turn on the space goes on as this
/// one. Refuses a space another move already takes. The move takes its own
/// space and every space whose stopped work it records, whose agents stay
/// stopped here until it ends.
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

/// Record that the move of `record`'s space wrote its package, moving on
/// from packing to `record`'s phase with the checkpoints the package holds.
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

/// Record that the destination of the move `ticket` of `space` has its
/// package, refusing a later move of the space.
pub(super) fn delivered(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    let delivered = change(tx, (space, Some(ticket)), &Event::Delivered, |_| {})?;
    ensure_changed(delivered)
}

/// Record that nothing of the package of the move of `space` left this
/// machine, so the move ends as one that packed only.
pub(super) fn unread(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    ensure_changed(change(tx, (space, Some(ticket)), &Event::Unread, |_| {})?)
}

/// Record that `claim`, which the worker of a move holds, carries the step
/// of the move of `space`, under way or waiting, if one is recorded.
pub(crate) fn carried_by(tx: &Write<'_>, space: &SpaceId, claim: ClaimId) -> Result<()> {
    let state = tx.state();
    let operations = operation_kinds::of_subject::<SpaceOperations>(&state, space).into_iter();
    let mut moves = operations.filter(|operation| operation.kind == SpaceOperationKind::Move);
    if let Some(operation) = moves.next() {
        SpaceOperations::claim(tx, operation.id, claim.into())?;
    }
    Ok(())
}

/// Record that whether the joined machine the move of `space` went to
/// claimed it is unknown until the hub settles it.
pub(crate) fn settling(tx: &Write<'_>, space: &SpaceId, ticket: &MoveTicket) -> Result<()> {
    let settling = change(tx, (space, Some(ticket)), &Event::ArrivalUnknown, |_| {})?;
    ensure_changed(settling)
}

/// Does nothing when that machine ended the space already. The move then
/// waits for the machine until `until`.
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

/// What forgetting a move found of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forgotten {
    /// It forgot the move, which waited for the turn of its space's agent or
    /// not.
    Ended { after_turn: bool },
    /// No move of the space is recorded, as once the space ended with it.
    Absent,
    /// A later move of the space stands, which it left as it is.
    Replaced,
}

/// Forgets the move `ticket` of `space`, leaving a later one as it is.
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

/// The move `id` that waited goes on packing as `record` says.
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

/// Record that the agent of the space `mover` asked for the move `order`,
/// which waits for its turn to end, in place of one it asked for before
/// that has not started. Refuses a space whose move is under way.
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

/// Record that the worker `worker` runs the move that waits on the space
/// `mover` until the worker takes the space, or with none that no worker
/// runs it.
pub fn started(tx: &Write<'_>, mover: &SpaceId, worker: Option<&str>) -> Result<()> {
    let Some((id, mut waiting_move)) = waiting(&tx.state(), mover)? else {
        bail!("no move of space {mover} waits");
    };
    waiting_move.worker = worker.map(str::to_owned);
    let record = SpaceOperation::Waiting(Box::new(waiting_move));
    SpaceOperations::rewrite(tx, id, record)
}

/// The moves that wait, by the space of the agent that asked for each.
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

/// Forgets the move that waits on the space `mover` for the worker
/// `worker`, which ended without taking the space, or with none, one that
/// never started. Returns whether there was one.
pub fn forget_untaken(tx: &Write<'_>, mover: &SpaceId, worker: Option<&str>) -> Result<bool> {
    match waiting(&tx.state(), mover)? {
        Some((id, waiting_move)) if waiting_move.worker.as_deref() == worker => {
            end(tx, id);
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// The move that waits on the space `mover`, by its operation.
fn waiting(state: &State, mover: &SpaceId) -> Result<Option<(OperationId, WaitingMove)>> {
    for operation in operation_kinds::of_subject::<SpaceOperations>(state, mover) {
        if let SpaceOperation::Waiting(waiting_move) = &operation.record {
            return Ok(Some((operation.id, (**waiting_move).clone())));
        }
    }
    Ok(None)
}

/// Forget the move `id` with the spaces it takes, which its removal
/// cascades to only once the transaction commits.
fn end(tx: &Write<'_>, id: OperationId) {
    taken::release(tx, id);
    SpaceOperations::finish(tx, id);
}

/// Moves the move of `space` on as the decision for `event` says, and
/// changes its record with `edit` unless the decision refuses the event.
/// With a `ticket`, only the move it names. Returns how that went: none
/// when no such move of the space is recorded, and the state that refused
/// the event.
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

/// Refuse a move that another path moved on, or that ended.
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

/// How far the move that carries each of `spaces` got, of those a move
/// carries: its own, or that of a space above it.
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

/// Those under way, which the moves that wait are not.
pub fn all(state: &State) -> Result<Vec<MoveRecord>> {
    let under_way = under_way(state)?.into_iter();
    Ok(under_way.map(|recorded| recorded.record).collect())
}

/// Those whose move holds its package for the joined machine that started
/// it and waits for that machine after `now`.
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

/// The move of `space` under way, while one is recorded.
fn recorded(state: &State, space: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operation_kinds::of_subject::<SpaceOperations>(state, space).into_iter();
    let mut moves = operations
        .filter(|operation| operation.kind == SpaceOperationKind::Move && !waits(operation));
    moves.next().map(read_operation).transpose()
}

fn waits(operation: &SpaceOperationRecord) -> bool {
    matches!(operation.record, SpaceOperation::Waiting(_))
}

/// Refuses a state a move lacks, and a record of another kind.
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
