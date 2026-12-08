//! Each migration builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each port core's table keeps, which stays, unread,
/// until the floor passes this migration.
pub(super) fn move_ports(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT workspace_id,name,port,env_var,record FROM ports")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (workspace, name): (String, String) = (row.get(0)?, row.get(1)?);
        let mut port = object(row, 4)?;
        if port.get("reason").is_some_and(Value::is_null) {
            port.remove("reason");
        }
        port.insert("workspace_id".into(), Value::from(workspace.as_str()));
        port.insert("name".into(), Value::from(name.as_str()));
        port.insert("port".into(), Value::from(row.get::<_, u16>(2)?));
        port.insert("env_var".into(), Value::from(row.get::<_, String>(3)?));
        let key = Key::of(&[&workspace, &name]);
        put_moved(db, "ports", &key, Some(&SpaceId::from(workspace)), &port)?;
    }
    Ok(())
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
