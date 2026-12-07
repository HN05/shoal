//! The Rust of the migrations that move the daemon base's tables into the
//! store's records. Each builds its records as JSON in the shape the kinds
//! had at that migration, which later changes to the kinds' types leave
//! alone.
use anyhow::{Context, Result};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each host whose forge the daemon recorded, before
/// the table goes.
pub(super) fn move_forge_hosts(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT host,record FROM forge_hosts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let host: String = row.get(0)?;
        let mut record = object(row, 1)?;
        record.insert("host".into(), Value::from(host.as_str()));
        put_moved(db, "forge_hosts", &Key::new(host), None, &record)?;
    }
    Ok(())
}

/// Append a record for each space an agent started in, before the table
/// goes.
pub(super) fn move_started_spaces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id FROM started_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let record = Map::from_iter([("space_id".to_owned(), Value::from(space.as_str()))]);
        let id = SpaceId::from(space);
        put_moved(
            db,
            "started_spaces",
            &Key::new(id.as_str()),
            Some(&id),
            &record,
        )?;
    }
    Ok(())
}

/// The repository, kind and key a record of runs keeps the runs of.
type RunsOf = (String, String, String);

/// Append a record for each key's runs, the latest first, before the
/// table goes.
pub(super) fn move_run_usage(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT repository_id,kind,key,family,ended_at,whole,oom_killed,record FROM run_usage
            ORDER BY repository_id,kind,key,ended_at DESC,rowid DESC",
    )?;
    let mut rows = statement.query([])?;
    let mut keys: Vec<(RunsOf, Map<String, Value>)> = Vec::new();
    while let Some(row) = rows.next()? {
        let id: RunsOf = (row.get(0)?, row.get(1)?, row.get(2)?);
        if keys.last().is_none_or(|(last, _)| *last != id) {
            let mut runs = Map::new();
            runs.insert("repository_id".into(), Value::from(id.0.as_str()));
            runs.insert("kind".into(), Value::from(id.1.as_str()));
            runs.insert("key".into(), serde_json::from_str(&id.2)?);
            if let Some(family) = row.get::<_, Option<String>>(3)? {
                runs.insert("family".into(), serde_json::from_str(&family)?);
            }
            runs.insert("runs".into(), Value::Array(Vec::new()));
            keys.push((id, runs));
        }
        let mut run = object(row, 7)?;
        run.insert("ended_at".into(), Value::from(row.get::<_, i64>(4)?));
        run.insert("whole".into(), Value::from(row.get::<_, bool>(5)?));
        run.insert("oom_killed".into(), Value::from(row.get::<_, bool>(6)?));
        let (_, runs) = keys.last_mut().expect("a key was pushed");
        if let Some(Value::Array(kept)) = runs.get_mut("runs") {
            kept.push(Value::Object(run));
        }
    }
    for ((repository, kind, key), runs) in keys {
        let id = Key::of(&[&repository, &kind, &key]);
        put_moved(db, "run_usage", &id, None, &runs)?;
    }
    Ok(())
}

/// The JSON object that column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let text: String = row.get(at)?;
    match serde_json::from_str(&text)? {
        Value::Object(object) => Ok(object),
        other => Err(anyhow::anyhow!("a record holds {other}, not an object"))
            .context("read a stored record"),
    }
}
