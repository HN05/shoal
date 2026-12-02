//! The rows of `checkpoint_numbers`: each workspace's last checkpoint
//! number, which outlives its checkpoints so a number never names a
//! second one.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// A workspace's checkpoint numbering, beside the workspace.
    NumberingRecord(Numbering) in checkpoint_numbers.record;
    schema = crate::SCHEMA;
    samples = tests::numberings();
}

/// What a numbering's record holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Numbering {
    /// The number of the workspace's latest checkpoint.
    last: CheckpointNumber,
}

/// The number after `last`, the first when there is none.
fn after(last: Option<CheckpointNumber>) -> CheckpointNumber {
    CheckpointNumber::new(last.map_or(1, |last| last.get() + 1))
}

/// Take the next checkpoint number of the workspace `id`.
pub(super) fn take(tx: &Write<'_>, id: &SpaceId) -> Result<CheckpointNumber> {
    let last = after(last(tx, id)?);
    set(tx, id, last)?;
    Ok(last)
}

/// Give the workspace `to` the numbering of `from`, keeping the later of
/// their last numbers, and forget `from`'s.
pub(super) fn reassign(tx: &Write<'_>, from: &SpaceId, to: &SpaceId) -> Result<()> {
    let Some(moved) = last(tx, from)? else {
        return Ok(());
    };
    let kept = last(tx, to)?.map_or(moved, |kept| kept.max(moved));
    set(tx, to, kept)?;
    tx.execute(
        "DELETE FROM checkpoint_numbers WHERE workspace_id=?1",
        [from],
    )?;
    Ok(())
}

fn last(db: &Connection, id: &SpaceId) -> Result<Option<CheckpointNumber>> {
    let record: Option<Json<NumberingRecord>> = db
        .query_row(
            "SELECT record FROM checkpoint_numbers WHERE workspace_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().last))
}

fn set(tx: &Write<'_>, id: &SpaceId, last: CheckpointNumber) -> Result<()> {
    tx.execute(
        "INSERT INTO checkpoint_numbers(workspace_id,record) VALUES (?1,?2)
            ON CONFLICT(workspace_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<NumberingRecord>::new(Numbering { last })],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
