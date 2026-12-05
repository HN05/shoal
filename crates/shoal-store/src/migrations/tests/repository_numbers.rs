//! Migration 445: each repository takes a number, in the order it was
//! registered.
use super::*;

#[test]
fn repositories_take_numbers_in_the_order_they_were_registered() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 440)?;
    let record = r#"{"source":"/repo","last_used":1,"workspaces_dir":"/repo","shared_url":null}"#;
    for id in ["web", "app", "api"] {
        db.execute(
            "INSERT INTO repositories(id,path,record) VALUES (?1,?1,?2)",
            [id, record],
        )?;
    }
    db.execute("DELETE FROM repositories WHERE id='app'", [])?;

    migrate_to(&mut db, 445)?;

    let mut statement = db.prepare("SELECT id, number FROM repositories ORDER BY number")?;
    let numbered = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, i64)>>>()?;
    assert_eq!(numbered, [("web".into(), 1), ("api".into(), 2)]);
    Ok(())
}
