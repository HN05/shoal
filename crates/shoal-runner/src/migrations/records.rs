//! Each migration builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each trigger's state, run, kept key, issue clock,
/// subject and taken request, and the last ID the runs took, before
/// their tables go.
pub(super) fn move_triggers(db: &Connection) -> Result<()> {
    move_states(db)?;
    move_runs(db)?;
    move_keyed(db, "trigger_keys", "key")?;
    move_keyed(db, "trigger_issues", "url")?;
    move_keyed(db, "trigger_subjects", "subject")?;
    move_keyed(db, "trigger_consumptions", "url")
}

fn move_states(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT scope,name,paused,record FROM trigger_states")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (scope, name): (String, String) = (row.get(0)?, row.get(1)?);
        let mut state = object(row, 3)?;
        state.retain(|_, value| !value.is_null());
        state.insert("scope".into(), Value::from(scope.as_str()));
        state.insert("name".into(), Value::from(name.as_str()));
        if row.get::<_, bool>(2)? {
            state.insert("paused".into(), Value::from(true));
        }
        put_moved(
            db,
            "trigger_states",
            &Key::of(&[&scope, &name]),
            None,
            &state,
        )?;
    }
    Ok(())
}

fn move_runs(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,scope,name,origin,outcome,launch,record FROM trigger_runs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut run = object(row, 6)?;
        run.retain(|_, value| !value.is_null());
        run.insert("id".into(), Value::from(id));
        for (name, at) in [("scope", 1), ("name", 2), ("origin", 3), ("outcome", 4)] {
            run.insert(name.into(), Value::from(row.get::<_, String>(at)?));
        }
        if let Some(launch) = row.get::<_, Option<String>>(5)? {
            run.insert("launch".into(), serde_json::from_str(&launch)?);
        }
        let space = (run.get("space_id").and_then(Value::as_str))
            .map(|space| SpaceId::from(space.to_owned()));
        put_moved(
            db,
            "trigger_runs",
            &Key::new(id.to_string()),
            space.as_ref(),
            &run,
        )?;
    }
    let latest = db.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='trigger_runs'",
        [],
        |row| row.get::<_, i64>(0),
    );
    match latest {
        Ok(id) => shoal_store::kind_ids::moved(db, "trigger_runs", id),
        // No run was ever recorded.
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Each row of `table`, which keys a record of a trigger by the column
/// `column` beside the trigger's scope and name.
fn move_keyed(db: &Connection, table: &str, column: &str) -> Result<()> {
    let mut statement = db.prepare(&format!(
        r#"SELECT scope,name,"{column}",record FROM "{table}""#
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (scope, name, keyed): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut record = object(row, 3)?;
        record.retain(|_, value| !value.is_null());
        record.insert("scope".into(), Value::from(scope.as_str()));
        record.insert("name".into(), Value::from(name.as_str()));
        record.insert(column.into(), Value::from(keyed.as_str()));
        let space = (record.get("space_id").and_then(Value::as_str))
            .map(|space| SpaceId::from(space.to_owned()));
        let key = Key::of(&[&scope, &name, &keyed]);
        put_moved(db, table, &key, space.as_ref(), &record)?;
    }
    Ok(())
}

/// Append a record for each repository's runner registration before its
/// table goes.
pub(super) fn move_registrations(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT repository_id,record FROM runners")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let repository: String = row.get(0)?;
        let mut registration = object(row, 1)?;
        registration.insert("repository_id".into(), Value::from(repository.as_str()));
        put_moved(db, "runners", &Key::new(repository), None, &registration)?;
    }
    Ok(())
}

/// Append a record for each job Shoal stopped to rerun before its table
/// goes.
pub(super) fn move_stopped_jobs(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT run_url,job_id,repository_id,record FROM ci_job_reruns")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (run, id, repository): (String, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut job = object(row, 3)?;
        job.insert("run".into(), Value::from(run.as_str()));
        job.insert("id".into(), Value::from(id));
        job.insert("repository_id".into(), Value::from(repository));
        let key = Key::of(&[&run, &id.to_string()]);
        put_moved(db, "ci_job_reruns", &key, None, &job)?;
    }
    Ok(())
}

/// Append a record for each job the runner left to other runners before
/// its table goes.
pub(super) fn move_passed_jobs(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT repository_id,handle FROM ci_passed_jobs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (repository, handle): (String, String) = (row.get(0)?, row.get(1)?);
        let mut job = Map::new();
        job.insert("repository_id".into(), Value::from(repository.as_str()));
        job.insert("handle".into(), Value::from(handle.as_str()));
        let key = Key::of(&[&repository, &handle]);
        put_moved(db, "ci_passed_jobs", &key, None, &job)?;
    }
    Ok(())
}

/// Append a record for each job the runner claimed, with the repository and
/// workspace core's `ci_jobs` keeps of it, before the runner's table goes.
/// Core keeps its table, unread, until the floor passes this migration.
pub(super) fn move_claims(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT c.id,c.repository_id,c.workspace_id,d.record,c.rowid
         FROM ci_jobs c JOIN ci_job_claims d USING(id)",
    )?;
    let mut rows = statement.query([])?;
    let mut last = None;
    while let Some(row) = rows.next()? {
        // The rows' order was the order the runner claimed them in.
        let number: i64 = row.get(4)?;
        last = last.max(Some(number));
        let (id, repository, workspace): (String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut claim = object(row, 3)?;
        claim.insert("id".into(), Value::from(id.as_str()));
        claim.insert("number".into(), Value::from(number));
        claim.insert("repository_id".into(), Value::from(repository));
        claim.insert("workspace_id".into(), Value::from(workspace.as_str()));
        let space = SpaceId::from(workspace);
        put_moved(db, "ci_job_claims", &Key::new(id), Some(&space), &claim)?;
    }
    match last {
        Some(last) => shoal_store::kind_ids::moved(db, "ci_job_claims", last),
        None => Ok(()),
    }
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
