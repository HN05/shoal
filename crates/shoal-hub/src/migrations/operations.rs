//! The preparations of the migrations that make the hub's operations
//! tables, as the store's declaration of an operations table makes them.
use anyhow::Result;
use rusqlite::Connection;

/// Migration 19's: the operations a machine runs on its own spaces.
pub(super) fn create_member(db: &Connection) -> Result<()> {
    db.execute_batch(shoal_store::operations_table!(
        "hub_member_operations",
        "spaces"
    ))?;
    Ok(())
}
