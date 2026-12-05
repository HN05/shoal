//! Migration 344: each column that holds JSON refuses other text.
use super::*;

/// A database of the floor holding a Shoal event, after the journal
/// deleted the one after it.
fn with_pruned_event() -> Result<Connection> {
    let db = at_floor()?;
    db.execute_batch(
        r#"INSERT INTO space_events(record) VALUES ('{"kind":"daemon_started"}');
        INSERT INTO space_events(record) VALUES ('{"kind":"daemon_stopped"}');
        DELETE FROM space_events WHERE id=2;"#,
    )?;
    Ok(db)
}

#[test]
fn rebuilt_tables_keep_their_rows_and_ids() -> Result<()> {
    let mut db = with_pruned_event()?;
    // Migration 443 moves the journal into the change log.
    migrate_to(&mut db, 442)?;
    let kept: (i64, String) = db.query_row("SELECT id,record FROM space_events", [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    assert_eq!(kept, (1, r#"{"kind":"daemon_started"}"#.to_owned()));
    db.execute(
        r#"INSERT INTO space_events(kind,bulk,record)
            VALUES ('daemon_restarted',0,'{"kind":"daemon_restarted"}')"#,
        [],
    )?;
    assert_eq!(db.last_insert_rowid(), 3);
    Ok(())
}

#[test]
fn a_json_column_refuses_text_that_is_no_json() -> Result<()> {
    let mut db = with_pruned_event()?;
    // Migration 443 moves the journal into the change log.
    migrate_to(&mut db, 442)?;
    let refused = db.execute(
        "INSERT INTO space_events(kind,bulk,record) VALUES ('daemon_restarted',0,'started')",
        [],
    );
    let error = refused.unwrap_err().to_string();
    assert!(error.contains("json_valid(record)"), "{error}");
    Ok(())
}
