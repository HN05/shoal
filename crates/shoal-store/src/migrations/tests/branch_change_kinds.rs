//! Migration 381: what a branch intent changes, in a column.
use super::*;

#[test]
fn an_intent_of_a_workspace_at_a_commit_creates_its_branch() -> Result<()> {
    let mut db = at_floor()?;
    crate::journal::register(&db)?;
    migrate_until(&mut db, 380)?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        BEGIN;
        INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
            VALUES ('named','/named','topic','ready','abc','/admin/named');
        INSERT INTO workspaces(id,path,state,base_commit,git_dir,start_commit)
            VALUES ('at','/at','ready','abc','/admin/at','abc');
        INSERT INTO spaces(id,repository_id,name) VALUES ('named','repo','n');
        INSERT INTO spaces(id,repository_id,name) VALUES ('at','repo','a');
        COMMIT;
        INSERT INTO workspace_renames(workspace_id,branch) VALUES ('named','fix'),('at','new');",
    )?;
    migrate(&mut db)?;
    let mut statement =
        db.prepare("SELECT workspace_id,kind FROM workspace_renames ORDER BY workspace_id")?;
    let rows = (statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?)
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    let expected = [("at", "create"), ("named", "rename")];
    assert_eq!(
        rows,
        expected.map(|(id, kind)| (id.to_owned(), kind.to_owned()))
    );
    Ok(())
}
