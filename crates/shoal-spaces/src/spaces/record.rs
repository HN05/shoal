//! Writes of a space's record, which `shoal-store` declares since the
//! journal and most subsystems read it.
use anyhow::{Context, Result};
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::space_records::{SpaceRecord, StoredSpace, of};

/// Change the record of the space `id` as `change` does. Returns the
/// record it had before.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut StoredSpace),
) -> Result<StoredSpace> {
    let before = of(&tx.read(), id)?.with_context(|| format!("no space {id}"))?;
    let mut after = before.clone();
    change(&mut after);
    if after != before {
        tx.execute(
            "UPDATE spaces SET record=?2 WHERE id=?1",
            params![id, Json::<SpaceRecord>::new(after)],
        )?;
        super::records::put_records(tx, id)?;
    }
    Ok(before)
}
