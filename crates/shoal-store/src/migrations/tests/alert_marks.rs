//! Migration 348: a held mark names each alert by its number and place.
use super::*;

#[test]
fn a_held_mark_names_each_alert_at_the_place_of_its_number() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        r#"INSERT INTO hub_outbox(seq,call,queued_at) VALUES
            (1,'{"mark_alerts":{"machine":"desk","marks":{"read":[4],"deleted":[5]}}}',0),
            (2,'{"report":{}}',0);"#,
    )?;
    migrate_until(&mut db, 348)?;
    assert_eq!(
        rows(&db, "hub_outbox")?,
        [
            r#"(1, '{"mark_alerts":{"machine":"desk","marks":{"deleted":[{"id":5,"seq":5}],"read":[{"id":4,"seq":4}]}}}', 0)"#,
            r#"(2, '{"report":{}}', 0)"#,
        ]
    );
    Ok(())
}
