use super::*;
use rusqlite::Connection;
use shoal_store::test_support::{migrated_with, write};

/// The alerts left.
fn left(db: &Connection) -> Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT id FROM alerts ORDER BY id")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn only_an_unread_alert_at_its_sequence_is_retracted() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    tx.execute_batch(
        "INSERT INTO alerts(id,seq,created_at,sender,recipient_id,read,record)
            VALUES (1,1,0,'user','00000000-0000-0000-0000-000000000000',0,'{\"kind\":\"message\",\"message\":\"one\"}'),
                (2,2,0,'user','00000000-0000-0000-0000-000000000000',1,'{\"kind\":\"message\",\"message\":\"two\"}');",
    )?;
    let retracted = [
        retract_unread(&tx, MarkedAlert { id: 1, seq: 7 })?,
        retract_unread(&tx, MarkedAlert { id: 2, seq: 2 })?,
        retract_unread(&tx, MarkedAlert { id: 1, seq: 1 })?,
    ];
    assert_eq!(retracted, [false, false, true]);
    assert_eq!(left(&tx)?, [2]);
    Ok(())
}

#[test]
fn alerts_about_a_subject_are_retracted_only_for_their_recipient() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    tx.execute_batch(
        "INSERT INTO alerts(id,seq,created_at,sender,recipient_id,read,record)
            VALUES (1,1,0,'user','a',0,'{\"kind\":\"message\",\"subject\":\"thread\",\"message\":\"one\"}'),
                (2,2,0,'user','a',1,'{\"kind\":\"message\",\"subject\":\"thread\",\"message\":\"two\"}'),
                (3,3,0,'user','00000000-0000-0000-0000-000000000000',0,'{\"kind\":\"message\",\"subject\":\"thread\",\"message\":\"three\"}'),
                (4,4,0,'user','a',0,'{\"kind\":\"message\",\"subject\":\"other\",\"message\":\"four\"}'),
                (5,5,0,'user','a',0,'{\"kind\":\"message\",\"subject\":\"thread\",\"message\":\"five\"}');",
    )?;
    let a = SpaceId::from("a");
    let retracted = [
        retract_unread_about(&tx, "thread", Some(&a))?,
        retract_unread_about(&tx, "thread", Some(&a))?,
    ];
    assert_eq!(retracted, [true, false]);
    assert_eq!(left(&tx)?, [2, 3, 4]);
    assert!(retract_unread_about(&tx, "thread", None)?);
    assert_eq!(left(&tx)?, [2, 4]);
    Ok(())
}
