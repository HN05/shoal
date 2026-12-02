//! The preparation of migration 391: the spaces' operations table, as the
//! store's declaration of an operations table makes it.
use anyhow::Result;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(crate::operations_table!("space_operations", "spaces"))?;
    Ok(())
}
