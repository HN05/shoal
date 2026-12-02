//! The records of moves in progress, written before any agent stops, so a
//! daemon restarted during a move finishes it from its record.
use shoal_store::Write;
use shoal_store::among::Among;
use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::refusal::{Reason, Refusal};
use crate::time::UnixTime;
use crate::transfer::{MovePhase, MoveRecord};
use shoal_ids::space_ids::SpaceId;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;

mod stored;

use stored::{
    CarryingRecord, CheckpointsRecord, DestinationKind, DestinationRecord, SavedBeforeRecord,
    StoredDestination, UnsavedRecord,
};

shoal_store::lifecycle! {
    /// How far a recorded move got.
    pub(super) MoveLifecycle(MovePhase) in space_moves.phase by space_id: SpaceId {
        Packing => Delivering, Delivered;
        Delivering => Packing, Delivered;
    }
}

const COLUMNS: &str =
    "space_id,destination,destination_kind,ticket,carrying,unsaved,phase,checkpoints,saved_before";

/// Refuses a space another move already takes. The move takes its own
/// space and every space whose stopped work it records, whose agents stay
/// stopped here until it ends.
pub fn insert(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    if read(tx, &record.space)?.is_some() {
        let message = "another move of this space is recorded; Shoal finishes it first";
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    let (destination, kind) = StoredDestination::split(&record.destination);
    tx.execute(
        "INSERT INTO space_moves(space_id,destination,destination_kind,ticket,carrying,unsaved,
            phase,checkpoints,saved_before,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            record.space,
            Json::<DestinationRecord>::new(destination),
            kind,
            record.ticket,
            Json::<CarryingRecord>::new(record.carrying.clone().into()),
            Json::<UnsavedRecord>::new(record.unsaved.clone().into()),
            record.phase,
            checkpoints(record),
            Json::<SavedBeforeRecord>::new(record.saved_before.clone()),
            UnixTime::now(),
        ],
    )?;
    for space in std::iter::once(&record.space).chain(record.saved_before.keys()) {
        tx.execute(
            "INSERT OR IGNORE INTO moving_spaces(space_id,move_id) VALUES (?1,?2)",
            params![space, record.space],
        )?;
    }
    Ok(())
}

/// Record that the move of `record`'s space wrote its package, moving on
/// from packing to `record`'s phase with the checkpoints the package holds.
pub(super) fn packed(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    let from = [MovePhase::Packing];
    let moved = MoveLifecycle::transition(tx, &record.space, &from, record.phase)?;
    advanced(moved)?;
    tx.execute(
        "UPDATE space_moves SET checkpoints=?2 WHERE space_id=?1",
        params![record.space, checkpoints(record)],
    )?;
    Ok(())
}

/// Record that the destination of the move of `space` has its package.
pub(super) fn delivered(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    let from = [MovePhase::Packing, MovePhase::Delivering];
    match MoveLifecycle::transition(tx, space, &from, MovePhase::Delivered)? {
        // A delivery that ended part way recorded it already.
        Transition::Stale(MovePhase::Delivered) => Ok(()),
        other => advanced(other),
    }
}

/// Record that nothing of the package of the move of `space` left this
/// machine, so the move ends as one that packed only.
pub(super) fn unread(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    let from = [MovePhase::Packing, MovePhase::Delivering];
    let moved = MoveLifecycle::transition(tx, space, &from, MovePhase::Packing)?;
    advanced(moved)
}

/// Refuse a move that another path moved on, or that ended.
fn advanced(transition: Transition<MovePhase>) -> Result<()> {
    match transition {
        Transition::Moved => Ok(()),
        Transition::Stale(phase) => bail!("the move of this space is {phase} already"),
        Transition::Gone => bail!("the move of this space ended meanwhile"),
    }
}

pub fn read(db: &Connection, space: &SpaceId) -> Result<Option<MoveRecord>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS} FROM space_moves WHERE space_id=?1"),
            [space],
            record,
        )
        .optional()?)
}

/// How far the move that carries each space `among` covers got, of those
/// a move carries: its own, or that of a space above it.
pub fn carrying_phases(db: &Connection, among: &Among) -> Result<HashMap<SpaceId, MovePhase>> {
    let sql = format!(
        "SELECT moving_spaces.space_id,space_moves.phase FROM moving_spaces
            JOIN space_moves ON space_moves.space_id=moving_spaces.move_id
            WHERE {}",
        Among::condition("moving_spaces.space_id")
    );
    Ok(db
        .prepare_cached(&sql)?
        .query_map([among], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn all(db: &Connection) -> Result<Vec<MoveRecord>> {
    Ok(db
        .prepare(&format!("SELECT {COLUMNS} FROM space_moves"))?
        .query_map([], record)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Those whose move holds its package for the joined machine that started
/// it and waits for that machine after `now`.
pub(super) fn held_after(db: &Connection, now: UnixTime) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare("SELECT space_id FROM space_moves WHERE destination_kind=?1 AND held_until>?2")?
        .query_map(params![DestinationKind::Held, now], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Does nothing when that machine ended the space already. The move then
/// waits for the machine until `until`.
pub(super) fn read_whole(tx: &Write<'_>, space: &SpaceId, until: UnixTime) -> Result<()> {
    let from = [MovePhase::Packing];
    match MoveLifecycle::transition(tx, space, &from, MovePhase::Delivering)? {
        // An earlier read, or the end it led to, moved it on already.
        Transition::Moved | Transition::Stale(_) => hold_until(tx, space, until),
        Transition::Gone => Ok(()),
    }
}

pub(super) fn hold_until(tx: &Write<'_>, space: &SpaceId, until: UnixTime) -> Result<()> {
    tx.execute(
        "UPDATE space_moves SET held_until=?2 WHERE space_id=?1",
        params![space, until],
    )?;
    Ok(())
}

pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM space_moves WHERE space_id=?1", [space])?;
    Ok(())
}

fn record(row: &Row<'_>) -> rusqlite::Result<MoveRecord> {
    let destination: Json<DestinationRecord> = row.get("destination")?;
    let destination = (destination.into_inner())
        .destination(row.get("destination_kind")?)
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, error.into())
        })?;
    Ok(MoveRecord {
        space: row.get("space_id")?,
        destination,
        ticket: row.get("ticket")?,
        carrying: row
            .get::<_, Json<CarryingRecord>>("carrying")?
            .into_inner()
            .into(),
        unsaved: row
            .get::<_, Json<UnsavedRecord>>("unsaved")?
            .into_inner()
            .into(),
        phase: row.get::<_, MovePhase>("phase")?,
        checkpoints: row
            .get::<_, Json<CheckpointsRecord>>("checkpoints")?
            .into_inner(),
        saved_before: row
            .get::<_, Json<SavedBeforeRecord>>("saved_before")?
            .into_inner(),
    })
}

/// The column value of the checkpoints `record`'s package holds.
fn checkpoints(record: &MoveRecord) -> Json<CheckpointsRecord> {
    Json::new(record.checkpoints.clone())
}

#[cfg(test)]
mod tests;
