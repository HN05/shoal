use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{integrations::IntegrationKind, transcripts::HandedOverSession};

use super::{Sides, continued_from, forget, record, started};

/// Handoffs as their rows keep them, which take every part of their shape.
pub(super) fn samples() -> Vec<Sides> {
    let samples = serde_json::json!([
        {
            "from": {"agent": "claude", "session": "before", "integration": "claude"},
            "to": {"agent": "codex", "integration": "codex"},
        },
        {
            "from": {"agent": "pi", "integration": "none"},
            "to": {"agent": "claude", "session": "after", "integration": "claude"},
        },
    ]);
    serde_json::from_value(samples).unwrap()
}

/// A chat without a repository, whose agent `codex` runs as `codex-run`.
fn chat() -> Result<Connection> {
    let db = crate::test_support::migrated()?;
    db.execute_batch(
        "INSERT INTO spaces(id,record) VALUES ('chat','{\"name\":\"chat\",\"mode\":\"chat\",\"created_at\":0}');
         INSERT INTO executions(id,space_id,state,record)
             VALUES ('codex-run','chat','running','{\"agent\":\"codex\"}');",
    )?;
    Ok(db)
}

fn side(agent: &str, session: Option<&str>, integration: IntegrationKind) -> HandedOverSession {
    HandedOverSession {
        agent: agent.parse().unwrap(),
        session: session.map(AgentSessionId::from),
        integration,
    }
}

fn space() -> SpaceId {
    SpaceId::from("chat".to_owned())
}

#[test]
fn the_new_tools_first_session_completes_the_handoff_and_journals_it() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db).unwrap();
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    let to = side("codex", None, IntegrationKind::Codex);
    record(db, &space(), &from, &to)?;
    let execution = ExecutionId::from("codex-run".to_owned());
    started(db, &space(), &execution, &AgentSessionId::from("after"))?;
    // A later session of the same agent starts nothing.
    started(db, &space(), &execution, &AgentSessionId::from("later"))?;

    let continued = continued_from(db, &space())?;
    assert_eq!(continued.len(), 1);
    assert_eq!(continued[&AgentSessionId::from("after")], from);
    let events: Vec<String> = db
        .prepare("SELECT record FROM space_events WHERE kind='converted'")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let [event] = events.as_slice() else {
        panic!("one converted event: {events:?}");
    };
    let event: serde_json::Value = serde_json::from_str(event)?;
    assert_eq!(
        event["handoff"],
        serde_json::json!({
            "from": {"agent": "claude", "session": "before", "integration": "claude"},
            "to": {"agent": "codex", "session": "after", "integration": "codex"},
        })
    );
    assert_eq!(event.get("worktree"), None);
    let details: shoal_protocol::events::EventDetails = serde_json::from_value(event)?;
    let shoal_protocol::events::SpaceEvent::Converted { handoff } = details.event else {
        anyhow::bail!("not a conversion: {:?}", details.event);
    };
    assert_eq!(
        handoff.map(|handoff| handoff.to.session),
        Some(Some("after".into()))
    );
    Ok(())
}

#[test]
fn a_session_of_another_agent_leaves_the_handoff_waiting() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db).unwrap();
    db.execute(
        "INSERT INTO executions(id,space_id,state,record)
         VALUES ('claude-run','chat','running','{\"agent\":\"claude\"}')",
        [],
    )?;
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    record(
        db,
        &space(),
        &from,
        &side("codex", None, IntegrationKind::Codex),
    )?;
    let claude = ExecutionId::from("claude-run".to_owned());
    started(db, &space(), &claude, &AgentSessionId::from("other"))?;
    assert!(continued_from(db, &space())?.is_empty());
    Ok(())
}

#[test]
fn a_new_handoff_drops_one_that_never_started_a_session() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db).unwrap();
    let claude = side("claude", Some("before"), IntegrationKind::Claude);
    let gemini = side("gemini", None, IntegrationKind::None);
    record(db, &space(), &claude, &gemini)?;
    record(
        db,
        &space(),
        &claude,
        &side("codex", None, IntegrationKind::Codex),
    )?;
    let count: i64 = db.query_row("SELECT COUNT(*) FROM agent_handoffs", [], |row| row.get(0))?;
    assert_eq!(count, 1);
    Ok(())
}

#[test]
fn forgetting_a_space_deletes_its_handoffs_alone() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db).unwrap();
    db.execute(
        "INSERT INTO spaces(id,record) VALUES ('other','{\"name\":\"other\",\"created_at\":0}')",
        [],
    )?;
    let other = SpaceId::from("other".to_owned());
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    let to = side("codex", None, IntegrationKind::Codex);
    for space in [space(), other.clone()] {
        record(db, &space, &from, &to)?;
    }
    forget(db, &space())?;
    let left: Vec<SpaceId> = db
        .prepare("SELECT space_id FROM agent_handoffs")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(left, [other]);
    Ok(())
}
