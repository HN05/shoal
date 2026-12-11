//! Writes of a space's record, which `shoal-store` declares since the
//! journal and most subsystems read it.
use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::space_records::{StoredSpace, of};

/// Change the record of the space `id` as `change` does. Returns the
/// record it had before.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut StoredSpace),
) -> Result<StoredSpace> {
    let before = of(&tx.state(), id).with_context(|| format!("no space {id}"))?;
    super::records::update_space(tx, id, |row| change(&mut row.record));
    Ok(before)
}
