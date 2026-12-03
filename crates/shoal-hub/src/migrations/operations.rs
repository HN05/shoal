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

/// Migration 20's: the operations the hub runs on the spaces its directory
/// lists.
pub(super) fn create_directory(db: &Connection) -> Result<()> {
    db.execute_batch(shoal_store::operations_table!(
        "hub_directory_operations",
        "hub_spaces",
        "space_id"
    ))?;
    Ok(())
}

/// Migration 21's: the operations the hub records of each machine, such as
/// the outcome of a move's ticket.
pub(super) fn create_machine(db: &Connection) -> Result<()> {
    db.execute_batch(shoal_store::operations_table!(
        "hub_machine_operations",
        "hub_members"
    ))?;
    Ok(())
}
