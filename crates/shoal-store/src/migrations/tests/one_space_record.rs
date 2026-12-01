//! Migration 352: a space's kind is whether it has a `workspaces` row, and
//! where a chat runs moves into columns of `spaces`.
use super::*;

/// A database at the floor with the repository `repo`, its workspace
/// `work`, the chat `beside` in that workspace's worktree, the chat `root`
/// without a repository in `/root`.
fn with_spaces() -> Result<Connection> {
    let db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
         INSERT INTO chats(id,workspace_id) VALUES ('beside','work');
         INSERT INTO spaces(id,kind,repository_id,name,mode)
             VALUES ('beside','chat','repo','beside','chat');
         INSERT INTO chats(id,root_dir) VALUES ('root','/root');
         INSERT INTO spaces(id,kind,repository_id,name,mode)
             VALUES ('root','chat',NULL,'root','orchestrate');
         COMMIT;",
    )?;
    Ok(db)
}

#[test]
fn a_chat_keeps_where_it_runs_in_columns_of_its_space() -> Result<()> {
    let mut db = with_spaces()?;

    migrate_to(&mut db, 352)?;

    let mut reading = db.prepare(
        "SELECT spaces.id,spaces.number,within_id,root_dir,workspaces.id IS NOT NULL
            FROM spaces LEFT JOIN workspaces USING(id) ORDER BY spaces.id",
    )?;
    let spaces = reading
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<(String, i64, Option<String>, Option<String>, bool)>>>()?;
    let space = |id: &str, number, within: Option<&str>, root: Option<&str>, worktree| {
        (
            id.to_owned(),
            number,
            within.map(str::to_owned),
            root.map(str::to_owned),
            worktree,
        )
    };
    assert_eq!(
        spaces,
        [
            space("beside", 2, Some("work"), None, false),
            space("root", 3, None, Some("/root"), false),
            space("work", 1, None, None, true),
        ]
    );
    Ok(())
}

#[test]
fn removing_a_space_after_the_migration_still_journals_and_clears_its_rows() -> Result<()> {
    let mut db = with_spaces()?;
    migrate_to(&mut db, 352)?;
    db.execute_batch(
        "INSERT INTO space_parents(space_id,parent_id) VALUES ('beside','root');
         INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
             VALUES ('beside','{}',1,'g','e');",
    )?;

    db.execute("DELETE FROM spaces WHERE id='beside'", [])?;

    let left: i64 = db.query_row(
        "SELECT (SELECT COUNT(*) FROM space_parents) + (SELECT COUNT(*) FROM agent_restarts)",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(left, 0);
    let removed: i64 = db.query_row(
        "SELECT COUNT(*) FROM space_events
            WHERE space_id='root' AND kind='child_removed' AND child_id='beside'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(removed, 1);
    Ok(())
}
