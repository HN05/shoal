//! The test of each [`lifecycle!`](crate::lifecycle) declaration.
use anyhow::{Result, ensure};

use crate::transitions::LifecycleColumn;

/// Check that the schema has `L`'s table with its column and key.
pub fn declared<L: LifecycleColumn>() -> Result<()> {
    let db = super::migrated()?;
    let columns = db
        .prepare(&format!(
            "SELECT name FROM pragma_table_info('{}')",
            L::TABLE
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for column in [L::COLUMN, L::KEY] {
        ensure!(
            columns.iter().any(|name| name == column),
            "the schema has no {}.{column}; it has {columns:?}",
            L::TABLE
        );
    }
    Ok(())
}
