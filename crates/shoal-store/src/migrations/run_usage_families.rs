//! The fill of migration 343: each command's runs take the family of its
//! key.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, params};
use shoal_protocol::runs::CommandKey;

pub(super) fn fill_families(db: &Connection) -> Result<()> {
    let keys = db
        .prepare("SELECT DISTINCT key FROM run_usage WHERE kind='command'")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for text in keys {
        let key: CommandKey =
            serde_json::from_str(&text).with_context(|| format!("run_usage command key {text}"))?;
        let Some(family) = key.family() else {
            continue;
        };
        db.execute(
            "UPDATE run_usage SET family=?2 WHERE kind='command' AND key=?1",
            params![text, serde_json::to_string(family)?],
        )?;
    }
    Ok(())
}
