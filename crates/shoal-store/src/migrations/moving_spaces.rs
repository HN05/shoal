//! The fill of migration 367: each recorded move takes its own space and
//! every space whose stopped work it recorded.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::Value;

pub(super) fn fill(db: &Connection) -> Result<()> {
    let rows = db
        .prepare("SELECT space_id,saved_before FROM space_moves")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, text) in rows {
        let saved: BTreeMap<String, Value> = serde_json::from_str(&text)
            .with_context(|| format!("space_moves row {id}: saved_before holds no object"))?;
        for space in std::iter::once(&id).chain(saved.keys()) {
            // A carried space removed meanwhile no longer moves.
            db.execute(
                "INSERT OR IGNORE INTO moving_spaces(space_id,move_id)
                    SELECT ?1,?2 WHERE EXISTS (SELECT 1 FROM spaces WHERE id=?1)",
                params![space, id],
            )?;
        }
    }
    Ok(())
}
