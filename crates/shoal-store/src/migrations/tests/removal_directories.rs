//! Migration 430: the identity an interrupted workspace removal recorded
//! moves into the workspace's record.
use super::*;
use serde_json::{Value, json};

#[test]
fn a_recorded_removal_directory_moves_into_its_workspace_s_record() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 429)?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,record) VALUES ('repo','/repo','{}');
        INSERT INTO spaces(id,repository_id,record,number)
            VALUES ('kept','repo','{\"name\":\"kept\"}',1),
                ('going','repo','{\"name\":\"going\"}',2);
        INSERT INTO workspaces(id,path,state,base_commit,git_dir,branch,record)
            VALUES ('kept','/work/kept','ready','cccccccccccccccccccccccccccccccccccccccc',
                    '/git/kept','kept','{\"lifecycle_generation\":2}'),
                ('going','/work/going','removing','cccccccccccccccccccccccccccccccccccccccc',
                    '/git/going','going','{\"lifecycle_generation\":3}');
        INSERT INTO removal_directories(workspace_id,identity) VALUES ('going','1:2');",
    )?;
    migrate_to(&mut db, 430)?;
    let record = |id: &str| -> Result<Value> {
        let text: String =
            db.query_row("SELECT record FROM workspaces WHERE id=?1", [id], |row| {
                row.get(0)
            })?;
        Ok(serde_json::from_str(&text)?)
    };
    assert_eq!(record("kept")?, json!({"lifecycle_generation": 2}));
    assert_eq!(
        record("going")?,
        json!({"lifecycle_generation": 3, "removal_directory": "1:2"})
    );
    Ok(())
}
