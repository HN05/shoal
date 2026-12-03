//! The migration that records each space taken over as a hand-over of the
//! machine it was taken from, in the hub's operations table of machines.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use super::super::SCHEMA;

#[test]
fn each_space_taken_over_becomes_a_hand_over_its_machine_retires() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 21)?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,public_key,record)
            VALUES ('laptop','machine','key-laptop','{\"name\":\"laptop\",\"joined_at\":1}');
         INSERT INTO hub_takeovers(space_id,member_id) VALUES ('plan','laptop');",
    )?;
    migrate_to(&mut db, &SCHEMA, 22)?;
    let mut statement =
        db.prepare("SELECT subject,kind,state,record FROM hub_machine_operations")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let expected = (
        "laptop".to_owned(),
        "handover".to_owned(),
        "claimed".to_owned(),
        r#"{"space":"plan"}"#.to_owned(),
    );
    assert_eq!(rows, [expected]);
    Ok(())
}
