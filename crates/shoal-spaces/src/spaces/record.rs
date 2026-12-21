//! `shoal-store` declares the space's record, since the journal and most
//! subsystems read it.
use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::space_records::{StoredSpace, of};

pub(crate) fn update(
    tx: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut StoredSpace),
) -> Result<StoredSpace> {
    let before = of(&tx.state(), id).with_context(|| format!("no space {id}"))?;
    super::records::update_space(tx, id, |row| change(&mut row.record));
    Ok(before)
}
