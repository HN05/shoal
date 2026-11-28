//! The preparation of migration 346. Each copy the hub keeps of another
//! machine's alert to the user takes its place in its machine's order,
//! which until now was its number.
use anyhow::{Context as _, Result};
use rusqlite::{Connection, params};

pub(super) fn place_copies(db: &Connection) -> Result<()> {
    let copies = db
        .prepare("SELECT member_id, id, alert FROM hub_user_alerts")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut update =
        db.prepare("UPDATE hub_user_alerts SET alert=?3 WHERE member_id=?1 AND id=?2")?;
    for (member, id, alert) in copies {
        let mut alert: serde_json::Value = serde_json::from_str(&alert)
            .with_context(|| format!("the hub's copy of {member}'s alert {id} is no JSON"))?;
        let object = (alert.as_object_mut())
            .with_context(|| format!("the hub's copy of {member}'s alert {id} is no object"))?;
        object.insert("seq".into(), id.into());
        update.execute(params![member, id, alert.to_string()])?;
    }
    Ok(())
}
