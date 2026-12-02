//! Migration 418: a claim keeps its ID in core and its state in
//! claim_states, and keeps what references it.
use super::*;

#[test]
fn a_claim_keeps_its_id_subjects_operations_and_sequence() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 417)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO claims(id,kind,mode,daemon_run)
             VALUES (3,'registry','exclusive','run'), (5,'gone','shared','run');
         DELETE FROM claims WHERE id=5;
         INSERT INTO claim_subjects(claim,subject) VALUES (3,'registry');
         INSERT INTO space_operations(subject,kind,state,claim,record)
             VALUES ('work','conversion','started',3,'{}');"#,
    )?;

    migrate_to(&mut db, 418)?;

    let state: (i64, String, String) =
        db.query_row("SELECT id,mode,record FROM claim_states", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    let record = r#"{"kind":"registry","daemon_run":"run"}"#;
    assert_eq!(state, (3, "exclusive".into(), record.into()));
    db.execute("DELETE FROM claims WHERE id=3", [])?;
    let left: (i64, i64, Option<i64>) = db.query_row(
        "SELECT (SELECT count(*) FROM claim_states), (SELECT count(*) FROM claim_subjects),
            (SELECT claim FROM space_operations)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(left, (0, 0, None));
    db.execute("INSERT INTO claims DEFAULT VALUES", [])?;
    assert_eq!(db.last_insert_rowid(), 6);
    Ok(())
}
