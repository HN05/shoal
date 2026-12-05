//! Migration 7: the posts' table, rebuilt to keep their records, keeps
//! what points at its posts and goes on numbering where it stopped.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

#[test]
fn a_post_keeps_its_id_and_the_changes_it_points_at() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 6)?;
    db.execute_batch(
        "INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
         INSERT INTO threads(id,number) VALUES (1,1);
         INSERT INTO thread_posts(id,thread_id,created_at,sender,text)
             VALUES (2,1,1,'space','Done.'), (3,1,1,'space','Gone.');
         DELETE FROM thread_posts WHERE id=3;
         INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,state,record)
             VALUES (1,'work',1,'repo','agent','binary','unchanged',
                 '{\"space_name\":\"worker\",\"made_at\":1,\"path\":\"logo.png\",\"before\":0,
                   \"added\":0,\"removed\":0,\"latest_path\":\"logo.png\"}');
         INSERT INTO thread_post_changes(post_id,change_id) VALUES (2,1);",
    )?;

    migrate_to(&mut db, &SCHEMA, 7)?;

    let kept: i64 = db.query_row("SELECT post_id FROM thread_post_changes", [], |row| {
        row.get(0)
    })?;
    assert_eq!(kept, 2);
    db.execute(
        "INSERT INTO thread_posts(thread_id,sender,record) VALUES (1,'shoal','{}')",
        [],
    )?;
    assert_eq!(db.last_insert_rowid(), 4);
    Ok(())
}
