//! The preparation of migration 8: the agents' operations table, as the
//! store's declaration of an operations table makes it.
use anyhow::Result;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(shoal_store::operations_table!("agent_operations", "spaces"))?;
    Ok(())
}
