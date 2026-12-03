//! Migration 431: an agent's stop names its cause as a typed value in the
//! journal's events and a removed space's saved agents.
use super::*;
use serde_json::{Value, json};

fn record(db: &Connection, sql: &str) -> Result<Value> {
    let text: String = db.query_row(sql, [], |row| row.get(0))?;
    Ok(serde_json::from_str(&text)?)
}

#[test]
fn an_agent_stopped_events_text_cause_becomes_the_cause_it_names() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 430)?;
    let stopped = |id: i64, cause: Value| {
        let record = json!({"kind": "agent_stopped", "agent": {"name": "claude", "cause": cause}});
        db.execute(
            "INSERT INTO space_events(id,kind,bulk,record) VALUES (?1,'agent_stopped',0,?2)",
            rusqlite::params![id, record.to_string()],
        )
    };
    stopped(
        1,
        json!({"kind": "protection", "reason": "critical memory pressure"}),
    )?;
    stopped(
        2,
        json!({"kind": "requested", "reason": "its space moves to another machine"}),
    )?;
    stopped(
        3,
        json!({"kind": "requested", "reason": "the daemon refused it"}),
    )?;
    stopped(4, json!({"kind": "idle_sleep"}))?;

    migrate_to(&mut db, 431)?;

    let cause = |id: i64| -> Result<Value> {
        let sql = format!("SELECT record FROM space_events WHERE id={id}");
        Ok(record(&db, &sql)?["agent"]["cause"].clone())
    };
    assert_eq!(cause(1)?, json!({"kind": "pressure", "load": "memory"}));
    assert_eq!(cause(2)?, json!({"kind": "moving"}));
    assert_eq!(cause(3)?, json!({"kind": "unknown"}));
    assert_eq!(cause(4)?, json!({"kind": "idle_sleep"}));
    Ok(())
}

#[test]
fn a_removed_spaces_saved_agents_name_their_cause() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 430)?;
    let removed = json!({
        "agents": [
            {"execution": "run-1", "record": {"agent": "claude", "mode": "worker",
                "stop_reason": "its terminal closed"}, "stopped_at": 1},
            {"execution": "run-2", "record": {"agent": "codex", "mode": "worker"},
                "stopped_at": 2},
        ],
        "last_sessions": [
            {"execution": "run-3", "agent": "claude", "mode": "worker",
                "stop": {"at": 3, "reason": "stopped by shoal stop"}},
            {"execution": "run-4", "agent": "claude", "mode": "worker"},
        ],
    });
    db.execute(
        "INSERT INTO removed_spaces(space_id,chat,expires_at,record) VALUES ('gone',1,9,?1)",
        [removed.to_string()],
    )?;

    migrate_to(&mut db, 431)?;

    let migrated = record(&db, "SELECT record FROM removed_spaces")?;
    assert_eq!(
        migrated["agents"][0]["record"],
        json!({"agent": "claude", "mode": "worker",
            "cause": {"kind": "signal", "signal": "SIGHUP", "reached": "wrapper"}})
    );
    assert_eq!(migrated["agents"][1], removed["agents"][1]);
    assert_eq!(
        migrated["last_sessions"][0]["stop"],
        json!({"at": 3, "cause": {"kind": "user_stop"}})
    );
    assert_eq!(migrated["last_sessions"][1], removed["last_sessions"][1]);
    Ok(())
}
