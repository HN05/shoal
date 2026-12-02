//! Migration 416: a queue entry's start moves to the agents schema's
//! queue_entries, as one record by its kind.
use super::*;
use serde_json::{Value, json};

#[test]
fn each_entry_s_start_moves_to_a_record_of_its_kind() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 415)?;
    db.execute_batch(
        r#"INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
         INSERT INTO agent_queue(id,kind,plan,env,state,narrowing,priority,issue_labels,source,
                 record)
             VALUES ('launch','launch','{"launch":{"prompt":null}}','{"TERM":"xterm"}','queued',
                 '{"merge":"direct"}',75,'[]','{"kind":"manual"}',
                 '{"name":"fix","agent":"claude","created_at":1}');
         INSERT INTO agent_queue(id,kind,env,execution_id,state,space_id,automatic,record)
             VALUES ('restore','restore',NULL,'run','queued','work',1,
                 '{"name":"work","agent":"claude","created_at":2}');"#,
    )?;
    let seq: i64 = db.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='agent_queue'",
        [],
        |row| row.get(0),
    )?;

    migrate_to(&mut db, 416)?;

    let record = |id: &str| -> Result<Value> {
        let text: String = db.query_row(
            "SELECT record FROM queue_entries WHERE entry_id=?1",
            [id],
            |row| row.get(0),
        )?;
        Ok(serde_json::from_str(&text)?)
    };
    assert_eq!(
        record("launch")?,
        json!({
            "kind": "launch", "entry": {"name": "fix", "agent": "claude", "created_at": 1},
            "plan": {"launch": {"prompt": null}}, "env": {"TERM": "xterm"},
            "narrowing": {"merge": "direct"}, "source": {"kind": "manual"}, "priority": 75,
        })
    );
    assert_eq!(
        record("restore")?,
        json!({
            "kind": "restore", "entry": {"name": "work", "agent": "claude", "created_at": 2},
            "automatic": true,
        })
    );
    let kept: i64 = db.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='agent_queue'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(kept, seq);
    Ok(())
}
