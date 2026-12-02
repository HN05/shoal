//! Migration 406: a thread keeps its number in core and the rest of its
//! row in thread_states, under the same ID.
use super::*;

#[test]
fn a_thread_keeps_its_id_posts_and_sequence_with_its_state_beside_it() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 405)?;
    db.execute_batch(
        "INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,holder_id)
             VALUES (1,'work',3,1,'question','Which?',1,'space','work'),
                 (4,'work',3,4,'question','Why?',1,'space','work'),
                 (6,'work',NULL,6,'question','Gone',1,'space','work');
         INSERT INTO thread_posts(id,thread_id,created_at,sender,text)
             VALUES (1,4,1,'space','Because.');
         DELETE FROM threads WHERE id=6;",
    )?;

    migrate_to(&mut db, 406)?;

    let numbers = db
        .prepare("SELECT n.id,n.space_number,n.number,t.name FROM threads n JOIN thread_states t ON t.id=n.id ORDER BY n.id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<rusqlite::Result<Vec<(i64, Option<u32>, u32, String)>>>()?;
    assert_eq!(
        numbers,
        [
            (1, Some(3), 1, "Which?".into()),
            (4, Some(3), 4, "Why?".into())
        ]
    );
    let posted: i64 = db.query_row("SELECT thread_id FROM thread_posts", [], |row| row.get(0))?;
    assert_eq!(posted, 4);
    let posts: String = db.query_row(
        "SELECT sql FROM sqlite_schema WHERE name='thread_posts'",
        [],
        |row| row.get(0),
    )?;
    assert!(posts.contains("REFERENCES threads(id)"), "{posts}");
    db.execute("INSERT INTO threads(space_number,number) VALUES (3,5)", [])?;
    assert_eq!(db.last_insert_rowid(), 7);
    Ok(())
}
