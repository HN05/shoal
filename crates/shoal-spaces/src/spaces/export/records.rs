//! The records of moves in progress: each an operation of the spaces'
//! operations table, written before any agent stops, so a daemon restarted
//! during a move finishes it from its state. The spaces a move takes are
//! its child rows in `moving_spaces`.
use shoal_store::Write;
use shoal_store::among::Among;
use shoal_store::operations::{self, Operation, OperationId};
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context as _, Result, bail};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{checkpoint_numbers::CheckpointNumber, move_tickets::MoveTicket};

use crate::refusal::{Reason, Refusal};
use crate::removal::UnsavedWork;
use crate::space_operations::{SpaceOperation, SpaceOperations};
use crate::state::SpaceOperationKind;
use crate::time::UnixTime;
use crate::transfer::{Carrying, MoveDestination, MovePhase, MoveRecord, StoppedExecutions};
use shoal_ids::space_ids::SpaceId;
use shoal_store::transitions::Transition;

pub mod decide;

use decide::{Event, Next};

shoal_store::lifecycle! {
    /// How far a recorded move got.
    pub(super) MoveSteps(MovePhase) in space_operations.state by id: OperationId
    where kind = SpaceOperationKind::Move {
        Packing => Delivering, Delivered;
        Delivering => Packing, Delivered;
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

/// Refuses a space another move already takes. The move takes its own
/// space and every space whose stopped work it records, whose agents stay
/// stopped here until it ends.
pub fn insert(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    if recorded(tx, &record.space)?.is_some() {
        let message = "another move of this space is recorded; Shoal finishes it first";
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    let stored = SpaceOperation::Move(Box::new(StoredMove::of(record)));
    let kind = SpaceOperationKind::Move;
    let id = operations::start::<SpaceOperations>(tx, &record.space, kind, &record.phase, stored)?;
    for space in std::iter::once(&record.space).chain(record.saved_before.keys()) {
        tx.execute(
            "INSERT OR IGNORE INTO moving_spaces(space_id,operation_id) VALUES (?1,?2)",
            params![space, id],
        )?;
    }
    Ok(())
}

/// Record that the move of `record`'s space wrote its package, moving on
/// from packing to `record`'s phase with the checkpoints the package holds.
pub(super) fn packed(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    let event = Event::Packed(record.phase);
    let changed = change(tx, &record.space, &event, |stored| {
        stored.checkpoints = record.checkpoints.clone();
    })?;
    ensure_changed(changed)
}

/// Record that the destination of the move of `space` has its package.
pub(super) fn delivered(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    ensure_changed(change(tx, space, &Event::Delivered, |_| {})?)
}

/// Record that nothing of the package of the move of `space` left this
/// machine, so the move ends as one that packed only.
pub(super) fn unread(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    ensure_changed(change(tx, space, &Event::Unread, |_| {})?)
}

/// Does nothing when that machine ended the space already. The move then
/// waits for the machine until `until`.
pub(super) fn read_whole(tx: &Write<'_>, space: &SpaceId, until: UnixTime) -> Result<()> {
    change(tx, space, &Event::ReadWhole, |stored| {
        stored.held_until = Some(until);
    })?;
    Ok(())
}

pub(crate) fn hold_until(tx: &Write<'_>, space: &SpaceId, until: UnixTime) -> Result<()> {
    let Some(recorded) = recorded(tx, space)? else {
        return Ok(());
    };
    let stored = StoredMove {
        held_until: Some(until),
        ..recorded.stored
    };
    operations::rewrite::<SpaceOperations>(tx, recorded.id, SpaceOperation::Move(Box::new(stored)))
}

pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    if let Some(recorded) = recorded(tx, space)? {
        operations::finish::<SpaceOperations>(tx, recorded.id)?;
    }
    Ok(())
}

/// Moves the move of `space` on as the decision for `event` says, and
/// changes its record with `edit` unless the decision refuses the event.
/// Returns how that went: none when no move of the space is recorded, and
/// the state that refused the event.
fn change(
    tx: &Write<'_>,
    space: &SpaceId,
    event: &Event,
    edit: impl FnOnce(&mut StoredMove),
) -> Result<Option<Result<(), MovePhase>>> {
    let Some(recorded) = recorded(tx, space)? else {
        return Ok(None);
    };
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
    operations::rewrite::<SpaceOperations>(tx, recorded.id, stored)?;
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

pub fn read(db: &Connection, space: &SpaceId) -> Result<Option<MoveRecord>> {
    Ok(recorded(db, space)?.map(|recorded| recorded.record))
}

/// How far the move that carries each space `among` covers got, of those
/// a move carries: its own, or that of a space above it.
pub fn carrying_phases(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, MovePhase>> {
    let sql = format!(
        "SELECT moving_spaces.space_id,space_operations.state FROM moving_spaces
            JOIN space_operations ON space_operations.id=moving_spaces.operation_id
            WHERE {}",
        Among::condition("moving_spaces.space_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn all(db: &Connection) -> Result<Vec<MoveRecord>> {
    let moves = operations::of_kind::<SpaceOperations>(db, SpaceOperationKind::Move)?;
    (moves.into_iter())
        .map(|operation| Ok(read_operation(operation)?.record))
        .collect()
}

/// Those whose move holds its package for the joined machine that started
/// it and waits for that machine after `now`.
pub(super) fn held_after(db: &Connection, now: UnixTime) -> Result<HashSet<SpaceId>> {
    let moves = operations::of_kind::<SpaceOperations>(db, SpaceOperationKind::Move)?;
    let mut held = HashSet::new();
    for operation in moves {
        let recorded = read_operation(operation)?;
        if decide::waits_for_reader(
            &recorded.record.destination,
            recorded.stored.held_until,
            now,
        ) {
            held.insert(recorded.record.space);
        }
    }
    Ok(held)
}

/// The move of `space`, while one is recorded.
fn recorded(db: &Connection, space: &SpaceId) -> Result<Option<Recorded>> {
    let operations = operations::of_subject::<SpaceOperations>(db, space)?.into_iter();
    let mut moves = operations.filter(|operation| operation.kind == SpaceOperationKind::Move);
    moves.next().map(read_operation).transpose()
}

/// Refuses a state a move lacks, and a record of another kind.
fn read_operation(operation: Operation<SpaceOperations>) -> Result<Recorded> {
    let phase: MovePhase = operation.state()?;
    let id = operation.id;
    let SpaceOperation::Move(stored) = operation.record else {
        bail!("the record of move {id} is a conversion's");
    };
    let stored = *stored;
    let record = MoveRecord {
        space: operation.subject,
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

/// The move of `space` as its operation, by its ID.
pub fn operation_of(db: &Connection, space: &SpaceId) -> Result<OperationId> {
    Ok(recorded(db, space)?
        .with_context(|| format!("no move of space {space} is in progress"))?
        .id)
}

#[cfg(test)]
pub(crate) mod tests;
