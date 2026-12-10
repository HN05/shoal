//! Migration 472: a space recorded in the `setup` mode is in `configure`.
use super::*;

#[test]
fn a_setup_space_takes_the_configure_mode() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 471)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,number,disposable,record) VALUES
            ('setup',1,0,'{"name":"setup","mode":"setup","created_at":1}'),
            ('plan',2,0,'{"name":"setup","mode":"plan","created_at":1}');"#,
    )?;

    migrate_to(&mut db, 472)?;

    let mode = |id: &str| -> Result<serde_json::Value> {
        let record: String =
            db.query_row("SELECT record FROM spaces WHERE id=?1", [id], |row| {
                row.get(0)
            })?;
        Ok(serde_json::from_str::<serde_json::Value>(&record)?["mode"].clone())
    };
    assert_eq!(mode("setup")?, "configure");
    assert_eq!(mode("plan")?, "plan");
    Ok(())
}
