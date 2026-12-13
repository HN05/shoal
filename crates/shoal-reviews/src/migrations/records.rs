//! Each migration builds its records as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

pub(super) fn move_reviews(db: &Connection) -> Result<()> {
    move_review_rows(db)?;
    move_reopens(db)
}

fn move_review_rows(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record
         FROM reviews",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, workspace): (i64, String) = (row.get(0)?, row.get(1)?);
        let review = review_record(row)?;
        let space = SpaceId::from(workspace);
        put_moved(
            db,
            "reviews",
            &Key::new(id.to_string()),
            Some(&space),
            &review,
        )?;
    }
    sequence_moved(
        db,
        "reviews",
        "SELECT seq FROM sqlite_sequence WHERE name='reviews'",
    )
}

fn review_record(row: &Row<'_>) -> Result<Map<String, Value>> {
    let mut review = object(row, 9)?;
    review.insert("id".into(), Value::from(row.get::<_, i64>(0)?));
    review.insert("workspace_id".into(), Value::from(row.get::<_, String>(1)?));
    review.insert("target".into(), Value::Object(object(row, 2)?));
    review.insert("opener".into(), Value::from(row.get::<_, String>(3)?));
    review.insert("opener_id".into(), Value::from(row.get::<_, String>(4)?));
    review.insert("state".into(), Value::from(row.get::<_, String>(6)?));
    if let Some(agent) = row.get::<_, Option<String>>(5)? {
        review.insert("agent".into(), Value::from(agent));
    }
    if let Some(verdict) = row.get::<_, Option<String>>(7)? {
        review.insert("verdict".into(), Value::from(verdict));
    }
    if row.get::<_, Option<String>>(8)?.is_some() {
        review.insert("posted".into(), Value::Object(object(row, 8)?));
    }
    Ok(review)
}

fn move_reopens(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT review_id,thread_id,rowid,record FROM review_reopens")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (review, thread, number): (i64, i64, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut reopen = object(row, 3)?;
        reopen.insert("review_id".into(), Value::from(review));
        reopen.insert("thread_id".into(), Value::from(thread));
        reopen.insert("number".into(), Value::from(number));
        let key = Key::of(&[&review.to_string(), &thread.to_string()]);
        put_moved(db, "review_reopens", &key, None, &reopen)?;
    }
    sequence_moved(
        db,
        "review_reopens",
        "SELECT MAX(rowid) FROM review_reopens",
    )
}

fn sequence_moved(db: &Connection, kind: &str, last: &str) -> Result<()> {
    let last: Option<Option<i64>> = db.query_row(last, [], |row| row.get(0)).optional()?;
    match last.flatten() {
        Some(last) => shoal_store::kind_ids::moved(db, kind, last),
        None => Ok(()),
    }
}

fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
