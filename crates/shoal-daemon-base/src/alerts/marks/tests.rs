use super::*;
use rusqlite::Connection;
use shoal_store::test_support::{migrated_with, write};

/// Unread alerts that wake no agent: 1 and 2 to the space `a`, 3 to `b`,
/// and to the user 4 and 5 from `a`, then 6 from `b`, 4 and 6 carrying a
/// turn's final message.
fn alerts(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO alerts(id,seq,created_at,kind,sender,recipient_id,space_id,message,wakes,in_chat)
            VALUES (1,1,0,'message','user','a',NULL,'one',0,0),
                (2,2,0,'message','user','a',NULL,'two',0,0),
                (3,3,0,'message','user','b',NULL,'three',0,0),
                (4,4,0,'message','space','00000000-0000-0000-0000-000000000000','a','four',0,1),
                (5,5,0,'message','space','00000000-0000-0000-0000-000000000000','a','five',0,0),
                (6,6,0,'message','space','00000000-0000-0000-0000-000000000000','b','six',0,1);",
    )?;
    Ok(())
}

/// The alerts whose `column` is set.
fn marked(db: &Connection, column: &str) -> Result<Vec<i64>> {
    let mut statement = db.prepare(&format!("SELECT id FROM alerts WHERE {column} ORDER BY id"))?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn an_alert_is_marked_read_only_for_its_recipient_at_its_sequence() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    alerts(&tx)?;
    let a = SpaceId::from("a");
    mark_read(&tx, &a, MarkedAlert { id: 1, seq: 1 })?;
    mark_read(&tx, &a, MarkedAlert { id: 2, seq: 9 })?;
    mark_read(&tx, &a, MarkedAlert { id: 3, seq: 3 })?;
    assert_eq!(marked(&tx, "read")?, [1]);
    Ok(())
}

#[test]
fn waking_and_in_chat_marks_set_only_the_alerts_named() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    alerts(&tx)?;
    mark_waking(&tx, 2)?;
    mark_in_chat(&tx, &[1, 3])?;
    assert_eq!(marked(&tx, "wakes")?, [2]);
    assert_eq!(marked(&tx, "in_chat")?, [1, 3, 4, 6]);
    Ok(())
}

#[test]
fn reading_in_chat_marks_read_only_the_sender_s_final_messages() -> Result<()> {
    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    alerts(&tx)?;
    mark_read_in_chat(&tx, &"a".into())?;
    assert_eq!(marked(&tx, "read")?, [4]);
    Ok(())
}
