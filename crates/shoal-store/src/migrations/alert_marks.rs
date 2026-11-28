//! The preparation of migration 348. A machine's held marks of another
//! machine's alerts name each alert by its number and place, and an alert
//! before migration 346 took the place of its number.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) fn place_held_marks(db: &Connection) -> Result<()> {
    let held = db
        .prepare("SELECT seq, call FROM hub_outbox")?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut update = db.prepare("UPDATE hub_outbox SET call=?2 WHERE seq=?1")?;
    for (seq, call) in held {
        let mut call: Value = serde_json::from_str(&call)
            .with_context(|| format!("the held call {seq} is no JSON"))?;
        let Some(marks) = call.pointer_mut("/mark_alerts/marks") else {
            continue;
        };
        for kind in ["read", "deleted"] {
            if let Some(numbers) = marks.get_mut(kind).and_then(Value::as_array_mut) {
                for number in numbers.iter_mut() {
                    *number = json!({"id": number.clone(), "seq": number.clone()});
                }
            }
        }
        update.execute(params![seq, call.to_string()])?;
    }
    Ok(())
}
