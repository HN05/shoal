//! Migration 5: a review that failed for its repository's false positives
//! counts as one whose reviewer could not run.
use anyhow::Result;
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

#[test]
fn a_false_positives_failure_becomes_an_execution_failure() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 4)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         INSERT INTO reviews(id,workspace_id,target,opener,agent,state,failure,record) VALUES
             (1,'work','{"kind":"workspace"}','shoal','claude','failed','invalid-false-positives','{}'),
             (2,'work','{"kind":"workspace"}','shoal','claude','failed','timed-out','{}');"#,
    )?;

    migrate_to(&mut db, &SCHEMA, 5)?;

    let mut statement = db.prepare("SELECT failure FROM reviews ORDER BY id")?;
    let failures = (statement.query_map([], |row| row.get::<_, String>(0))?)
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(failures, ["execution-failed", "timed-out"]);
    Ok(())
}
