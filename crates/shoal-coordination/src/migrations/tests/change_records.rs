//! Migration 4: a change's table, rebuilt to keep its record, keeps the
//! posts that point at its changes.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

#[test]
fn a_post_keeps_the_changes_it_points_at() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 3)?;
    db.execute_batch(
        "INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
         INSERT INTO threads(id,number) VALUES (1,1);
         INSERT INTO thread_posts(id,thread_id,created_at,sender,text)
             VALUES (1,1,1,'space','Done.');
         INSERT INTO space_changes(id,space_id,space_name,number,repository_id,author,kind,
                 made_at,path,size,latest_path,state)
             VALUES (1,'work','worker',1,'repo','agent','binary',1,'logo.png',2048,'logo.png',
                 'unchanged');
         INSERT INTO thread_post_changes(post_id,change_id) VALUES (1,1);",
    )?;

    migrate_to(&mut db, &SCHEMA, 4)?;

    let kept: i64 = db.query_row("SELECT COUNT(*) FROM thread_post_changes", [], |row| {
        row.get(0)
    })?;
    assert_eq!(kept, 1);
    Ok(())
}
