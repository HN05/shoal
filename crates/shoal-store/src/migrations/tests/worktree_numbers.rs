//! Migration 462: each worktree takes a number of its own.
use super::*;

#[test]
fn each_worktree_takes_the_numbers_from_one_in_the_order_it_was_recorded() -> Result<()> {
    let mut db = at_floor()?;
    crate::journal::register_quiet(&db)?;
    db.execute_batch(
        "INSERT INTO repositories(id,number,path,name,contribution,record)
            VALUES ('repo',1,'/repo',NULL,0,'{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":null,\"shared_url\":null}');
        INSERT INTO spaces(id,repository_id,number,record) VALUES
            ('late','repo',3,'{\"name\":\"late\",\"created_at\":0}'),
            ('early','repo',8,'{\"name\":\"early\",\"created_at\":0}');
        INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir) VALUES
            ('early','/work/early','early','ready','abc','/git/early'),
            ('late','/work/late','late','ready','abc','/git/late');",
    )?;

    migrate_to(&mut db, 462)?;

    let numbers: Vec<(String, u32)> = db
        .prepare("SELECT id,worktree_number FROM workspaces ORDER BY worktree_number")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(numbers, [("early".into(), 1), ("late".into(), 2)]);
    Ok(())
}
