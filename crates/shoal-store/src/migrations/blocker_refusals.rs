//! The preparation of migration 417. A blocker the forge refused as a
//! dependency now shows in the body of its space's assigned issue, so
//! Shoal no longer keeps the forge's refusal. Each journal event drops
//! where such a blocker was recorded, which its record never said: the
//! issue it was refused on.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;

pub(super) fn drop_refusals(db: &Connection) -> Result<()> {
    let rows = {
        let mut reading =
            db.prepare("SELECT rowid,record FROM space_events WHERE record LIKE '%\"refused\"%'")?;
        let rows = reading.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows?.collect::<rusqlite::Result<Vec<(i64, String)>>>()?
    };
    for (rowid, record) in rows {
        // A record that is no JSON stays as it is, for reads to leave out.
        let Ok(mut event) = serde_json::from_str::<Value>(&record) else {
            continue;
        };
        if drop_refused(&mut event) {
            db.execute(
                "UPDATE space_events SET record=?2 WHERE rowid=?1",
                params![rowid, event.to_string()],
            )?;
        }
    }
    Ok(())
}

/// Drop each `recorded` of `value` that holds a refusal, wherever it
/// nests: in an event's blocker, or in the blockers of its progress and
/// their steps. Returns whether it dropped any.
fn drop_refused(value: &mut Value) -> bool {
    match value {
        Value::Object(fields) => {
            let refused = (fields.get("recorded"))
                .is_some_and(|recorded| !recorded["shoal_only"]["reason"]["refused"].is_null());
            if refused {
                fields.remove("recorded");
            }
            let mut dropped = refused;
            for field in fields.values_mut() {
                dropped |= drop_refused(field);
            }
            dropped
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |dropped, item| drop_refused(item) | dropped),
        _ => false,
    }
}
