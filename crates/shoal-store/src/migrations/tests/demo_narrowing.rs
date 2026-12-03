//! Migrations 421 and 422: a demo keeps in core what its triggers journal,
//! and its launch moves to the demos schema's demo_launches.
use super::*;
use serde_json::{Value, json};

#[test]
fn a_demo_s_launch_moves_out_and_core_keeps_its_preset_and_environment() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 420)?;
    db.execute_batch(
        r#"BEGIN;
         INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('work','/work','work','ready','abc','/admin');
         COMMIT;
         INSERT INTO executions(id,space_id,state) VALUES ('sim','work','running');
         INSERT INTO demos(execution_id,workspace_id,name,started_at,record,has_run)
             VALUES ('sim','work','app',7,'{"id":"launch-0","preset":"simulator",
                 "environment":{"SHOAL_SIM_UDID":"U"},"host":"tmux"}',1);
         INSERT INTO executions(id,space_id,state) VALUES ('tui','work','running');
         INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
             VALUES ('tui','work','tui',8,'{"id":"launch-1","host":"zellij"}');"#,
    )?;

    migrate_to(&mut db, 422)?;

    let records = |table: &str, id: &str| -> Result<Value> {
        let text: String = db.query_row(
            &format!("SELECT record FROM {table} WHERE execution_id=?1"),
            [id],
            |row| row.get(0),
        )?;
        Ok(serde_json::from_str(&text)?)
    };
    assert_eq!(
        records("demos", "sim")?,
        json!({"preset": "simulator", "environment": {"SHOAL_SIM_UDID": "U"}})
    );
    assert_eq!(records("demos", "tui")?, json!({}));
    assert_eq!(
        records("demo_launches", "sim")?,
        json!({"id": "launch-0", "host": "tmux", "started_at": 7})
    );
    assert_eq!(
        records("demo_launches", "tui")?,
        json!({"id": "launch-1", "host": "zellij", "started_at": 8})
    );
    Ok(())
}
