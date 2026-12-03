//! The preparation of migration 16: the operations table on removed
//! spaces' records, as the store's declaration of an operations table makes
//! it.
use anyhow::Result;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(shoal_store::operations_table!(
        "removed_space_operations",
        "removed_spaces",
        "space_id"
    ))?;
    Ok(())
}
