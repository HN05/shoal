//! Migration 388: a restart the user asked for names space 0 as its asker.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn a_restart_the_user_asked_for_names_space_0() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 387)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('mine','mine'),('asked','asked'),('lead','lead');
         INSERT INTO agent_restarts(space_id,restart,asked_by,recorded_at,generation,execution)
             VALUES ('mine','{}',NULL,1,'g','e'),('asked','{}','lead',1,'g','e');",
    )?;

    migrate_to(&mut db, 388)?;

    let askers = db
        .prepare("SELECT space_id,asked_by FROM agent_restarts ORDER BY space_id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        askers,
        [
            ("asked".to_owned(), "lead".to_owned()),
            ("mine".to_owned(), SpaceId::ROOT.to_owned()),
        ]
    );
    Ok(())
}
