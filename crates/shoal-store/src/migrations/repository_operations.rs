//! The preparation of migration 428: the repositories' operations table, as
//! the store's declaration of an operations table makes it.
use anyhow::Result;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(crate::operations_table!(
        "repository_operations",
        "repositories"
    ))?;
    Ok(())
}
