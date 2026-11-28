//! Migration 345: each member of a hub has a number.
use super::*;

fn numbered(db: &Connection) -> Result<Vec<(String, String, Option<i64>)>> {
    let mut statement = db.prepare("SELECT id, name, number FROM hub_members ORDER BY id")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn members_the_hub_admits_take_numbers_in_join_order() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at,revoked_at) VALUES
            ('a','machine','laptop','k1',30,NULL),
            ('b','machine','hub','k2',10,NULL),
            ('c','device','phone','k3',20,25),
            ('d','device','tablet','k4',30,NULL);",
    )?;
    migrate(&mut db)?;
    assert_eq!(
        numbered(&db)?,
        [
            ("a".into(), "laptop".into(), Some(2)),
            ("b".into(), "hub".into(), Some(1)),
            ("c".into(), "phone".into(), None),
            ("d".into(), "tablet".into(), Some(3)),
        ]
    );
    Ok(())
}

#[test]
fn a_name_made_only_of_digits_takes_a_suffix() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES
            ('a','machine','2','k1',1), ('b','machine','m2','k2',2);",
    )?;
    migrate(&mut db)?;
    assert_eq!(
        numbered(&db)?,
        [
            ("a".into(), "2-1".into(), Some(1)),
            ("b".into(), "m2".into(), Some(2)),
        ]
    );
    Ok(())
}
