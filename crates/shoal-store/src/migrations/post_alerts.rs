//! The preparation of migration 350. The hub's summaries of other machines'
//! spaces hold their threads' posts, each naming the alert that carried it
//! by its number and place, which migration 346 made the same.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) fn place_summary_posts(db: &Connection) -> Result<()> {
    for table in ["hub_spaces", "hub_space_copies"] {
        let summaries = db
            .prepare(&format!("SELECT rowid, summary FROM {table}"))?
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut update = db.prepare(&format!("UPDATE {table} SET summary=?2 WHERE rowid=?1"))?;
        for (row, summary) in summaries {
            let mut summary: Value = serde_json::from_str(&summary)
                .with_context(|| format!("{table} row {row} holds no JSON summary"))?;
            if place_alerts(&mut summary) {
                update.execute(params![row, summary.to_string()])?;
            }
        }
    }
    Ok(())
}

/// Give each post of each thread in `summary` its alert's place, leaving
/// what a post carries, such as its surface, as it is; whether any changed.
fn place_alerts(summary: &mut Value) -> bool {
    let Some(threads) = summary.get_mut("threads").and_then(Value::as_array_mut) else {
        return false;
    };
    let posts = (threads.iter_mut())
        .filter_map(|thread| thread.get_mut("posts").and_then(Value::as_array_mut))
        .flatten()
        .filter_map(Value::as_object_mut);
    let mut changed = false;
    for post in posts {
        if let Some(id) = post.remove("alert_id") {
            if !id.is_null() {
                post.insert("alert".into(), json!({"id": id, "seq": id}));
            }
            changed = true;
        }
    }
    changed
}
