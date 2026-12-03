//! Migration 8: a protection stop and a restore Shoal queued on its own
//! name the agent's cause as a typed value, with whether it stopped between
//! turns.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

fn record(db: &Connection, sql: &str, id: &str) -> Result<Value> {
    let text: String = db.query_row(sql, [id], |row| row.get(0))?;
    Ok(serde_json::from_str(&text)?)
}

#[test]
fn a_protection_stop_names_its_cause() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 8)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO executions(id,space_id,state) VALUES ('load','work','running'),
             ('idle','work','running'), ('odd','work','running');
         INSERT INTO agent_stops(execution_id,record) VALUES
             ('load','{"reason":"sustained CPU overload","resumes_when":"system load is healthy"}'),
             ('idle','{"reason":"critical memory pressure","resumes_when":"an update arrives for it"}'),
             ('odd','{"reason":"memory is low","resumes_when":"memory is free"}');"#,
    )?;

    migrate_to(&mut db, &SCHEMA, 9)?;

    let stop = |id| {
        record(
            &db,
            "SELECT record FROM agent_stops WHERE execution_id=?1",
            id,
        )
    };
    assert_eq!(
        stop("load")?,
        json!({"cause": {"kind": "pressure", "load": "cpu"}})
    );
    assert_eq!(
        stop("idle")?,
        json!({"cause": {"kind": "pressure", "load": "memory"}, "between_turns": true})
    );
    assert_eq!(stop("odd")?, json!({"cause": {"kind": "unknown"}}));
    Ok(())
}

#[test]
fn a_queued_restore_names_its_agents_cause() -> Result<()> {
    let mut db = quiet_floor()?;
    migrate_to(&mut db, &SCHEMA, 8)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
             VALUES ('blocked','restore','queued','work','run-1'),
                 ('plain','restore','queued','work','run-2');
         INSERT INTO queue_entries(entry_id,record) VALUES
             ('blocked','{"kind":"restore","automatic":true,"entry":{"name":"work",
                 "agent":"claude","created_at":1,"stop_reason":"its space is blocked",
                 "wakes_when":"nothing blocks its space"}}'),
             ('plain','{"kind":"restore","entry":{"name":"work","agent":"claude",
                 "created_at":1}}');"#,
    )?;

    migrate_to(&mut db, &SCHEMA, 9)?;

    let entry = |id| -> Result<Value> {
        let sql = "SELECT record FROM queue_entries WHERE entry_id=?1";
        Ok(record(&db, sql, id)?["entry"].clone())
    };
    assert_eq!(
        entry("blocked")?,
        json!({"name": "work", "agent": "claude", "created_at": 1,
            "cause": {"kind": "blocked"}, "between_turns": true})
    );
    assert_eq!(
        entry("plain")?,
        json!({"name": "work", "agent": "claude", "created_at": 1})
    );
    Ok(())
}
