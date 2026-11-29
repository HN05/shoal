//! The records of moves in progress, written before any agent stops, so a
//! daemon restarted during a move finishes it from its record.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::refusal::{Reason, Refusal};
use crate::time::UnixTime;
use crate::transfer::{MovePhase, MoveRecord};
use shoal_ids::space_ids::SpaceId;
use shoal_store::records::Json;

mod stored;

use stored::{
    CarryingRecord, CheckpointsRecord, DestinationKind, DestinationRecord, SavedBeforeRecord,
    StoredDestination, UnsavedRecord,
};

const COLUMNS: &str =
    "space_id,destination,destination_kind,ticket,carrying,unsaved,phase,checkpoints,saved_before";

/// Refuses a space another move already takes.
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
    Ok(())
}

/// Records the checkpoints its package holds too.
pub(super) fn advance(tx: &Write<'_>, record: &MoveRecord) -> Result<()> {
    let changed = tx.execute(
        "UPDATE space_moves SET phase=?2,checkpoints=?3 WHERE space_id=?1",
        params![record.space, record.phase, checkpoints(record)],
    )?;
    anyhow::ensure!(changed == 1, "the move of this space ended meanwhile");
    Ok(())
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
    tx.execute(
        "UPDATE space_moves SET phase=iif(phase='packing','delivering',phase),held_until=?2
            WHERE space_id=?1",
        params![space, until],
    )?;
    Ok(())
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
