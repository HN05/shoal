//! Migration 383: an alert to the user goes to space 0.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn an_alert_to_the_user_goes_to_space_0_and_keeps_its_place() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 382)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('talk','talk');
         INSERT INTO alerts(id,created_at,kind,sender,recipient_id,message)
             VALUES (4,1,'info','shoal',NULL,'to the user'),
                 (7,1,'info','shoal','talk','to talk');
         INSERT INTO alert_attachments(alert_id,position,path) VALUES (4,0,'/kept');",
    )?;
    let places = |db: &Connection| -> Result<Vec<(i64, i64, Option<String>)>> {
        Ok(db
            .prepare("SELECT id,seq,recipient_id FROM alerts ORDER BY id")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    };
    let seqs: Vec<i64> = places(&db)?.into_iter().map(|(_, seq, _)| seq).collect();

    migrate_to(&mut db, 383)?;

    assert_eq!(
        places(&db)?,
        [
            (4, seqs[0], Some(SpaceId::ROOT.to_owned())),
            (7, seqs[1], Some("talk".to_owned()))
        ]
    );
    let attached: i64 = db.query_row("SELECT COUNT(*) FROM alert_attachments", [], |row| {
        row.get(0)
    })?;
    assert_eq!(attached, 1);
    Ok(())
}
