//! Migration 382: space 0, which stands for the user, is the root of the
//! space tree, and every other space has a parent.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn space_0_is_recorded_and_each_top_level_space_goes_below_it_quietly() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 381)?;
    db.execute_batch(
        "INSERT INTO spaces(id,name) VALUES ('top','top'),('child','child'),('away','away');
         INSERT INTO space_parents(space_id,parent_id)
             VALUES ('child','top'),('away','elsewhere');",
    )?;
    let events = |db: &Connection| -> Result<i64> {
        Ok(db.query_row("SELECT COUNT(*) FROM space_events", [], |row| row.get(0))?)
    };
    let before = events(&db)?;

    // The migration itself journals nothing, which the journal would show.
    crate::journal::register(&db)?;
    migrate_until(&mut db, 382)?;

    let root: (i64, String) = db.query_row(
        "SELECT number,mode FROM spaces WHERE id=?1 AND repository_id IS NULL",
        [SpaceId::ROOT],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(root, (0, "root".into()));
    let parents = db
        .prepare("SELECT space_id,parent_id FROM space_parents ORDER BY space_id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        parents,
        [
            ("away".into(), "elsewhere".into()),
            ("child".into(), "top".into()),
            ("top".into(), SpaceId::ROOT.into()),
        ]
    );
    assert_eq!(events(&db)?, before);
    Ok(())
}
