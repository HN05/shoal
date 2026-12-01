//! Migration 387: a lease the user acquired names space 0 as its acquirer.
use super::*;
use shoal_ids::space_ids::SpaceId;

#[test]
fn the_user_s_leases_name_space_0_and_an_agent_s_keep_their_space() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 386)?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
         BEGIN;
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,name) VALUES ('work','repo','work');
         COMMIT;
         INSERT INTO resource_pools(scope,name,definition) VALUES ('global','pool','{}');
         INSERT INTO resource_leases(id,workspace_id,scope,pool,name,resource,created_at,acquirer,
                 acquirer_id)
             VALUES ('mine','work','global','pool','mine','pool',1,'user',NULL),
                 ('agent','work','global','pool','agent','pool',1,'agent','work');
         INSERT INTO repository_resource_leases(lease_id,repository_id,path)
             VALUES ('mine','repo','/repo');
         INSERT INTO container_projects(workspace_id,project,runtime,compose,state,acquirer)
             VALUES ('work','work','docker','compose.yml','running','user');",
    )?;

    migrate_to(&mut db, 387)?;

    let leases = db
        .prepare("SELECT id,acquirer_id FROM resource_leases ORDER BY id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    assert_eq!(
        leases,
        [
            ("agent".to_owned(), "work".to_owned()),
            ("mine".to_owned(), SpaceId::ROOT.to_owned()),
        ]
    );
    let kept: i64 = db.query_row(
        "SELECT COUNT(*) FROM repository_resource_leases",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(kept, 1);
    let container: String =
        db.query_row("SELECT acquirer_id FROM container_projects", [], |row| {
            row.get(0)
        })?;
    assert_eq!(container, SpaceId::ROOT);
    Ok(())
}
