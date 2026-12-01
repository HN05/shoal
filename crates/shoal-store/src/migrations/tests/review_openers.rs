//! Migration 386: a review the user writes names space 0 as its opener.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn the_user_s_review_names_space_0_and_shoal_s_names_none() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 385)?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,name) VALUES ('work','repo','work');
         COMMIT;
         INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,created_at)
             VALUES (1,'work','{\"kind\":\"workspace\"}','user',NULL,NULL,'pending',1),
                 (2,'work','{\"kind\":\"workspace\"}','space','work',NULL,'finished',1),
                 (3,'work','{\"kind\":\"workspace\"}','shoal',NULL,'codex','finished',1);
         INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,
                 holder_id)
             VALUES (9,'work',1,1,'review','Reopened',1,'shoal','work');
         INSERT INTO review_reopens(review_id,thread_id) VALUES (1,9);",
    )?;

    migrate_to(&mut db, 386)?;

    let openers = db
        .prepare("SELECT opener_id FROM reviews ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<Option<String>>>>()?;
    assert_eq!(
        openers,
        [
            Some(SpaceId::ROOT.to_owned()),
            Some("work".to_owned()),
            None
        ]
    );
    let reopens: i64 = db.query_row("SELECT COUNT(*) FROM review_reopens", [], |row| row.get(0))?;
    assert_eq!(reopens, 1);
    Ok(())
}
