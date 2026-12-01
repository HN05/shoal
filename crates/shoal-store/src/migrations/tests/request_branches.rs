//! Migration 381's fill: stored requests name the workspace branch they bind.
use super::*;

/// Migrate a request of the workspace on `topic` whose specification is
/// `specification`, and return the specification it then holds.
fn migrated(specification: &str) -> Result<serde_json::Value> {
    let mut db = at_floor()?;
    crate::journal::register(&db)?;
    migrate_until(&mut db, 380)?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        BEGIN;
        INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
            VALUES ('w','/w','topic','ready','abc','/admin');
        INSERT INTO spaces(id,repository_id,name) VALUES ('w','repo','w');
        COMMIT;",
    )?;
    let record = format!(
        r#"{{"created_at":1,"decided_at":null,"lifetime":"workspace","reason":"","space":"w","specification":{specification}}}"#
    );
    db.execute(
        "INSERT INTO access_requests(id,space_id,target_key,name,status,record,active,space_number,number)
            VALUES ('r','w','push','x','pending',?1,1,1,1)",
        [record],
    )?;
    migrate(&mut db)?;
    let record: String =
        db.query_row("SELECT record FROM access_requests", [], |row| row.get(0))?;
    Ok(serde_json::from_str::<serde_json::Value>(&record)?["specification"].clone())
}

#[test]
fn a_held_push_of_the_workspaces_branch_binds_it() -> Result<()> {
    let push = migrated(r#"{"remote":"origin","destination":"refs/heads/topic","commit":"abc"}"#)?;
    assert_eq!(push["source"], "topic");
    let other = migrated(r#"{"remote":"origin","destination":"refs/heads/other","commit":"abc"}"#)?;
    assert!(other.get("source").is_none(), "{other}");
    Ok(())
}

#[test]
fn a_pr_proposal_binds_the_branch_its_head_names() -> Result<()> {
    let pull = migrated(
        r#"{"commit":"abc","pull":{"title":"T","body":"","head":"topic","base":"main","draft":false,"labels":[],"reviewers":[],"attachments":[]},
            "push":{"remote":"origin","destination":"refs/heads/topic","commit":"abc"}}"#,
    )?;
    assert_eq!(
        (pull["branch"].as_str(), pull["push"]["source"].as_str()),
        (Some("topic"), Some("topic"))
    );
    Ok(())
}
