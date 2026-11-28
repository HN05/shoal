//! Migration 347: the hub gives an alert's number again after a quiet
//! period.
use super::*;

#[test]
fn the_hub_holds_back_every_number_it_gave_that_nothing_holds() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at)
            VALUES ('desk','machine','desk','k1',1);
        INSERT INTO hub_alert_sequence(id,next) VALUES (1,5);
        INSERT INTO hub_alert_numbers(number,member_id,spare) VALUES (2,'desk',1);",
    )?;
    migrate(&mut db)?;
    let freed: Vec<i64> = db
        .prepare("SELECT number FROM hub_freed_alert_numbers ORDER BY number")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(freed, [1, 3, 4]);
    Ok(())
}

#[test]
fn a_machine_forgets_the_spares_it_took_before() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO hub_alert_numbering(id,spares,taken,seen) VALUES (1,'[5,6,7]',6,0);",
    )?;
    migrate(&mut db)?;
    assert_eq!(rows(&db, "hub_alert_numbering_spares")?, ["(7)"]);
    Ok(())
}
