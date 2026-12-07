//! The Rust of the migrations that move the hub's tables into the store's
//! records. Each builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// Append a record for each escalated thread, taken nonce, known tree and
/// kept CI job, before their tables go.
pub(super) fn move_leaves(db: &Connection) -> Result<()> {
    move_escalations(db)?;
    move_nonces(db)?;
    move_known_tree(db)?;
    move_job_reruns(db)
}

fn move_escalations(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT space_id,number,created_at FROM hub_escalated_threads")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, number, created_at): (String, i64, i64) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let key = Key::of(&[&space, &number.to_string(), &created_at.to_string()]);
        let record = serde_json::json!({
            "space_id": space, "number": number, "created_at": created_at,
        });
        let space = SpaceId::from(space);
        put_moved(db, "hub_escalated_threads", &key, Some(&space), &record)?;
    }
    Ok(())
}

fn move_nonces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT nonce,expires_at FROM hub_forward_nonces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (nonce, expires_at): (String, i64) = (row.get(0)?, row.get(1)?);
        let record = serde_json::json!({ "nonce": nonce, "expires_at": expires_at });
        put_moved(db, "hub_forward_nonces", &Key::new(nonce), None, &record)?;
    }
    Ok(())
}

fn move_known_tree(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT tree FROM hub_known_tree")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let tree = Value::Object(object(row, 0)?);
        put_moved(db, "hub_known_tree", &Key::new("tree"), None, &tree)?;
    }
    Ok(())
}

fn move_job_reruns(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT run_url,job_id,member_id,record FROM hub_ci_job_reruns")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (run, job, member): (String, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut record = object(row, 3)?;
        let key = Key::of(&[&run, &job.to_string()]);
        record.insert("run".into(), Value::from(run));
        record.insert("job".into(), Value::from(job));
        record.insert("member_id".into(), Value::from(member));
        put_moved(db, "hub_ci_job_reruns", &key, None, &record)?;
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
