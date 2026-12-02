//! Migration 409: a turn retry's failure, attempt and times move to the
//! agents schema's turn_retries.
use super::*;

#[test]
fn a_retry_s_failure_attempt_and_times_move_to_its_agents_record() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 408)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,name) VALUES ('work','work');
         INSERT INTO space_turn_retries(space_id,execution_id,failure,attempt,delivered,record)
             VALUES ('work','agent','rate_limited',2,1,'{"due_at":5,"resets_at":3}');"#,
    )?;

    migrate_to(&mut db, 409)?;

    let core: (String, bool) = db.query_row(
        "SELECT execution_id,delivered FROM space_turn_retries WHERE space_id='work'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(core, ("agent".to_owned(), true));
    let record: String = db.query_row(
        "SELECT record FROM turn_retries WHERE space_id='work'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&record)?,
        serde_json::json!({"failure": "rate_limited", "attempt": 2, "due_at": 5, "resets_at": 3})
    );
    Ok(())
}
