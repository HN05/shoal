//! The fill of migration 381: each stored PR proposal names the workspace
//! branch it comes from. Releases before it opened a PR only with the
//! workspace's branch as its head, so the head names that branch.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::Value;

pub(super) fn fill(db: &Connection) -> Result<()> {
    let rows = db
        .prepare("SELECT id,record FROM access_requests")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, text) in rows {
        let mut record: Value = serde_json::from_str(&text)
            .with_context(|| format!("access_requests row {id} holds no JSON"))?;
        let specification = &mut record["specification"];
        let Some(head) = specification["pull"]["head"].as_str().map(str::to_owned) else {
            continue;
        };
        if specification.get("branch").is_some() {
            continue;
        }
        specification["branch"] = Value::String(head);
        db.execute(
            "UPDATE access_requests SET record=?2 WHERE id=?1",
            params![id, record.to_string()],
        )?;
    }
    Ok(())
}
