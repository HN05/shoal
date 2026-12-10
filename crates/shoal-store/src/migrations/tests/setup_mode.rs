//! Migration 472: a space recorded in the `setup` mode is a workspace's
//! `worker` or a chat's `configure`.
use super::*;

#[test]
fn a_setup_workspace_works_as_a_worker_and_a_setup_chat_configures() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 471)?;
    db.execute_batch(
        r#"INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{"source":"/repo","last_used":1,"workspaces_dir":"/repo","shared_url":null}');
        INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES
            ('workspace','repo',1,0,'{"name":"setup","mode":"setup","created_at":1}'),
            ('chat',NULL,2,0,'{"name":"setup","mode":"setup","created_at":1}'),
            ('plan',NULL,3,0,'{"name":"plan","mode":"plan","created_at":1}');"#,
    )?;

    migrate_to(&mut db, 472)?;

    let mode = |id: &str| -> Result<serde_json::Value> {
        let query = "SELECT record FROM spaces WHERE id=?1";
        let record: String = db.query_row(query, [id], |row| row.get(0))?;
        Ok(serde_json::from_str::<serde_json::Value>(&record)?["mode"].clone())
    };
    assert_eq!(mode("workspace")?, "worker");
    assert_eq!(mode("chat")?, "configure");
    assert_eq!(mode("plan")?, "plan");
    Ok(())
}
