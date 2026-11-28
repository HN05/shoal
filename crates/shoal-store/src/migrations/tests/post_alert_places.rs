//! Migration 350: a post keeps the place of the alert that carried it.
use super::*;

#[test]
fn a_post_s_alert_takes_the_place_of_its_number() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener)
            VALUES (1,'work',3,1,'question','Which?',1,'space');
        INSERT INTO thread_posts(id,thread_id,created_at,sender,text,alert_id)
            VALUES (1,1,1,'space','Sent',12), (2,1,2,'space','Delivered',NULL);",
    )?;
    migrate(&mut db)?;
    let places: Vec<(i64, Option<i64>)> = db
        .prepare("SELECT id, alert_seq FROM thread_posts ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(places, [(1, Some(12)), (2, None)]);
    Ok(())
}
