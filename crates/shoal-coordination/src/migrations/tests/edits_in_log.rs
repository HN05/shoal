//! Migrations 9 and 10: agents' edits move into the change log, one entry
//! for each tool call's edits, and a post points at the same edits there.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::SCHEMA;

/// The record version 8 kept of an edit to `path` made at `at`.
fn record(path: &str, at: i64) -> String {
    format!(
        r#"{{"space_name":"worker","made_at":{at},"path":"{path}","before":0,"added":0,"removed":0,"latest_path":"{path}"}}"#
    )
}

#[test]
fn a_post_points_at_the_same_edits_once_they_move_into_the_log() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 8)?;
    db.execute_batch(
        "INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
         INSERT INTO threads(id,number) VALUES (1,1);
         INSERT INTO thread_posts(id,thread_id,sender,record) VALUES (2,1,'space','{}');",
    )?;
    let edits = [(1, "a.png", 1), (2, "b.png", 1), (3, "a.png", 2)];
    for (number, path, at) in edits {
        db.execute(
            "INSERT INTO space_changes(id,space_id,number,repository_id,author,kind,state,record)
                VALUES (?1,'work',?1,'repo','agent','binary','unchanged',?2)",
            rusqlite::params![number, record(path, at)],
        )?;
    }
    db.execute_batch("INSERT INTO thread_post_changes(post_id,change_id) VALUES (2,2), (2,3);")?;

    migrate_to(&mut db, &SCHEMA, 10)?;

    let entries: Vec<(i64, u32, u32)> = db
        .prepare("SELECT sequence,first,last FROM edit_entries ORDER BY sequence")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let [(call, 1, 2), (next, 3, 3)] = entries[..] else {
        panic!("one entry for each time's edits: {entries:?}");
    };
    let pointed: Vec<(i64, u32)> = db
        .prepare("SELECT sequence,number FROM thread_post_edits ORDER BY number")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(pointed, [(call, 2), (next, 3)]);
    Ok(())
}
