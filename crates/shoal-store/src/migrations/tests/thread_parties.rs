//! Migration 384: the user takes part in threads as space 0.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn the_user_s_side_of_a_thread_names_space_0_and_shoal_s_stays_empty() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 383)?;
    db.execute_batch(
        "INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,
                opener_id,outcome,resolved_by,resolver_id,resolved_at)
            VALUES (1,'work',1,1,'question','asked by the user',1,'user',NULL,NULL,
                    'answered','user',NULL,2),
                (2,'work',1,2,'request','asked by Shoal',1,'shoal','work',NULL,NULL,NULL,NULL,NULL);
         INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,forwards,
                forwarded_to)
            VALUES (1,1,1,'opener','user',NULL,'from the user',0,NULL),
                (2,1,1,'holder','space','work','to the user',1,NULL),
                (3,2,1,'opener','shoal',NULL,'from Shoal',0,NULL);",
    )?;

    migrate_to(&mut db, 384)?;

    let root = Some(SpaceId::ROOT.to_owned());
    let threads = db
        .prepare("SELECT holder_id,opener_id,resolver_id FROM threads ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, Option<String>, Option<String>)>>>()?;
    assert_eq!(
        threads,
        [
            (SpaceId::ROOT.to_owned(), root.clone(), root.clone()),
            ("work".to_owned(), None, None),
        ]
    );
    let posts = db
        .prepare("SELECT sender_id,forwarded_to FROM thread_posts ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(Option<String>, Option<String>)>>>()?;
    assert_eq!(
        posts,
        [
            (root.clone(), None),
            (Some("work".to_owned()), root),
            (None, None),
        ]
    );
    Ok(())
}
