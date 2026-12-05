//! The Rust of the migration that moves the demos' tables into the store's
//! records. It builds each record as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, ensure};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each demo, demo start and viewer, before their
/// tables go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_demos(db)?;
    move_starts(db)?;
    move_viewers(db)
}

/// Each demo, its launch's two records and its columns in one record.
fn move_demos(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT demos.execution_id,demos.workspace_id,demos.name,demos.has_run,
                demos.record,demo_launches.record
            FROM demos JOIN demo_launches ON demo_launches.execution_id=demos.execution_id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (execution, workspace): (String, String) = (row.get(0)?, row.get(1)?);
        let mut demo = object(row, 5)?;
        demo.extend(object(row, 4)?);
        demo.insert("execution_id".into(), Value::from(execution.as_str()));
        demo.insert("workspace_id".into(), Value::from(workspace.as_str()));
        demo.insert("name".into(), Value::from(row.get::<_, String>(2)?));
        if row.get::<_, bool>(3)? {
            demo.insert("has_run".into(), Value::from(true));
        }
        let space = SpaceId::from(workspace);
        put_moved(db, "demos", &Key::new(execution), Some(&space), &demo)?;
    }
    Ok(())
}

/// Each start, its columns in its record.
fn move_starts(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT launch_id,workspace_id,name,state,error,record FROM demo_starts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (launch, workspace): (String, String) = (row.get(0)?, row.get(1)?);
        let mut start = object(row, 5)?;
        start.insert("launch_id".into(), Value::from(launch.as_str()));
        start.insert("workspace_id".into(), Value::from(workspace.as_str()));
        start.insert("name".into(), Value::from(row.get::<_, String>(2)?));
        start.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        if let Some(error) = row.get::<_, Option<String>>(4)? {
            start.insert("error".into(), Value::from(error));
        }
        let space = SpaceId::from(workspace);
        put_moved(db, "demo_starts", &Key::new(launch), Some(&space), &start)?;
    }
    Ok(())
}

/// Each viewer, its columns in its record.
fn move_viewers(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT execution_id,serving,record FROM demo_viewers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let execution: String = row.get(0)?;
        let mut viewer = object(row, 2)?;
        viewer.insert("execution_id".into(), Value::from(execution.as_str()));
        if row.get::<_, bool>(1)? {
            viewer.insert("serving".into(), Value::from(true));
        }
        put_moved(db, "demo_viewers", &Key::new(execution), None, &viewer)?;
    }
    Ok(())
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        anyhow::bail!("a record that is no JSON object");
    };
    ensure!(
        !object.contains_key("execution_id"),
        "a record that names its key"
    );
    Ok(object)
}
