//! Migration 389: the files of a top-level space record space 0 as their
//! parent.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn a_top_level_space_s_files_record_space_0_and_keep_their_ids() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 388)?;
    // The journal reads the files' events in today's shape, which the
    // trigger of version 388 does not pass.
    db.execute_batch(
        "DROP TRIGGER file_added;
         INSERT INTO space_files(id,space_id,space,parent_id,source,name,path,bytes,created_at,
                 attached_by)
             VALUES (3,'top','top',NULL,'added','a.md','/a.md',1,1,'{\"kind\":\"user\"}'),
                 (5,'child','child','top','added','b.md','/b.md',1,1,'{\"kind\":\"user\"}');",
    )?;

    migrate_to(&mut db, 389)?;

    let parents = db
        .prepare("SELECT id,parent_id FROM space_files ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    assert_eq!(
        parents,
        [(3, SpaceId::ROOT.to_owned()), (5, "top".to_owned())]
    );
    Ok(())
}
