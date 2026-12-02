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
        "INSERT INTO alerts(id,seq,created_at,kind,sender,recipient_id,message,read)
            VALUES (1,1,0,'message','user','00000000-0000-0000-0000-000000000000','one',0),
                (2,2,0,'message','user','00000000-0000-0000-0000-000000000000','two',1);",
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
        "INSERT INTO alerts(id,seq,created_at,kind,sender,recipient_id,subject,message,read)
            VALUES (1,1,0,'message','user','a','thread','one',0),
                (2,2,0,'message','user','a','thread','two',1),
                (3,3,0,'message','user','00000000-0000-0000-0000-000000000000','thread','three',0),
                (4,4,0,'message','user','a','other','four',0),
                (5,5,0,'message','user','a','thread','five',0);",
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
