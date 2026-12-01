//! Migration 374: a space, not its workspace, records whether it is
//! disposable.
use super::*;

#[test]
fn each_workspace_keeps_its_flag_on_its_space() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,disposable)
             VALUES ('scratch','/scratch','scratch','ready','abc','/admin/scratch',1),
                 ('work','/work','work','ready','abc','/admin/work',0);
         INSERT INTO spaces(id,kind,repository_id,name)
             VALUES ('scratch','workspace','repo','scratch'), ('work','workspace','repo','work');
         COMMIT;",
    )?;

    migrate_to(&mut db, 374)?;

    let mut reading = db.prepare("SELECT id,disposable FROM spaces ORDER BY id")?;
    let spaces = reading
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, bool)>>>()?;
    assert_eq!(spaces, [("scratch".into(), true), ("work".into(), false)]);
    Ok(())
}
