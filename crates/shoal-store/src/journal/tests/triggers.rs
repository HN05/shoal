//! The store's schema keeps no trigger that records events, since their
//! writers journal them, and the functions the triggers of earlier
//! migrations call refuse what no trigger records.
use super::*;

/// The triggers whose SQL records events.
fn recording_triggers(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT name FROM sqlite_schema WHERE type='trigger'
            AND (sql LIKE '%journal_append(%' OR sql LIKE '%journal_amend_created_base(%')
            ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn no_trigger_records_events() -> Result<()> {
    let triggers = recording_triggers(&migrated()?)?;
    assert!(triggers.is_empty(), "{triggers:?}");
    Ok(())
}

#[test]
fn a_kind_the_journal_does_not_know_fails_the_statement() -> Result<()> {
    let db = migrated()?;
    let call = |sql: &str| db.query_row(sql, [], |_| Ok(()));
    let unknown = call("SELECT journal_append('deleted','work',json_object())");
    let error = format!("{:#}", unknown.unwrap_err());
    assert!(error.contains("unknown event kind deleted"), "{error}");
    let unexpected = call("SELECT journal_append('renamed','work',json_object('name','retry'))");
    let error = format!("{:#}", unexpected.unwrap_err());
    assert!(error.contains("invalid trigger source"), "{error}");
    Ok(())
}
