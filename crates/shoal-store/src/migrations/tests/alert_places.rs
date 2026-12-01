//! Migration 346: alerts keep their place apart from their numbers, which
//! a hub may give again.
use super::*;

#[test]
fn an_alert_keeps_its_place_and_a_new_one_takes_the_next() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO alerts(id,created_at,kind,sender,message) VALUES
            (3,0,'message','user','a'), (7,0,'message','user','b');
        DELETE FROM alerts WHERE id=7;",
    )?;
    migrate_to(&mut db, 346)?;
    db.execute(
        "INSERT INTO alerts(id,created_at,kind,sender,message) VALUES (2,0,'message','user','c')",
        [],
    )?;
    let places: Vec<(i64, i64)> = db
        .prepare("SELECT id, seq FROM alerts ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(places, [(2, 8), (3, 3)]);
    Ok(())
}

#[test]
fn the_hub_s_copy_of_another_machine_s_alert_takes_its_place() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at)
            VALUES ('desk','machine','desk','k1',1);
        INSERT INTO hub_user_alerts(member_id,id,alert) VALUES ('desk',4,'{\"id\":4}');",
    )?;
    migrate_until(&mut db, 348)?;
    assert_eq!(
        rows(&db, "hub_user_alerts")?,
        [r#"('desk', 4, '{"id":4,"seq":4}', 0, 0, 4)"#]
    );
    Ok(())
}
