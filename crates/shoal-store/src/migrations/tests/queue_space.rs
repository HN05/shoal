//! Migration 353: a launch in a workspace names it as its space, as a
//! chat's launch does.
use super::*;

#[test]
fn a_launch_keeps_the_workspace_it_opened_as_its_space() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
         COMMIT;
         INSERT INTO agent_queue(seq,id,kind,repository_id,name,agent,plan,env,state,created_at,
                 opens_workspace_id)
             VALUES (4,'opens','launch','repo','work','claude',
                     '{\"launch\":{\"agent\":\"claude\",\"prompt\":null}}','{}','queued',1,'work'),
                 (6,'unrecorded','launch','repo','talk','claude',
                     '{\"launch\":{\"agent\":\"claude\",\"prompt\":null}}','{}','queued',1,NULL);",
    )?;

    migrate(&mut db)?;

    let mut reading = db.prepare("SELECT seq,id,space_id FROM agent_queue ORDER BY seq")?;
    let entries = reading
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String, Option<String>)>>>()?;
    assert_eq!(
        entries,
        [
            (4, "opens".into(), Some("work".into())),
            (6, "unrecorded".into(), None)
        ]
    );
    Ok(())
}
