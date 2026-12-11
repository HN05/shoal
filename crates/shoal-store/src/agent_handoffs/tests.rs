use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{integrations::IntegrationKind, transcripts::HandedOverSession};

use super::{HandoffKind, StoredHandoff, continued_from, forget, record, started};

/// Handoffs as their records keep them, which take every part of their
/// shape.
pub(super) fn samples() -> Vec<StoredHandoff> {
    let samples = serde_json::json!([
        {
            "space_id": "chat",
            "number": 1,
            "from": {"agent": "claude", "session": "before", "integration": "claude"},
            "to": {"agent": "codex", "integration": "codex"},
        },
        {
            "space_id": "chat",
            "number": 2,
            "from": {"agent": "pi", "integration": "none"},
            "to": {"agent": "claude", "session": "after", "integration": "claude"},
            "session": "started",
        },
        {
            "space_id": "chat",
            "number": 3,
            "from": {"agent": "opencode", "integration": "acp"},
            "to": {"agent": "codex", "integration": "codex"},
        },
    ]);
    serde_json::from_value(samples).unwrap()
}

/// A chat without a repository, whose agent `codex` runs as `codex-run`.
fn chat() -> Result<Connection> {
    let mut db = crate::test_support::migrated()?;
    db.execute_batch(
        "INSERT INTO spaces(id,record) VALUES ('chat','{\"name\":\"chat\",\"mode\":\"chat\",\"created_at\":0}');",
    )?;
    crate::test_support::seeded(&mut db, |tx| {
        crate::test_support::seeds::rows_recorded(tx)?;
        running(tx, "codex-run", "codex")
    })?;
    Ok(db)
}

/// Record the execution `id` of the chat, which runs `agent`.
fn running(tx: &crate::Write<'_>, id: &str, agent: &str) -> Result<()> {
    let mut execution = shoal_protocol::test_support::execution(id, "chat");
    execution.agent = Some(agent.into());
    crate::test_support::seeds::execution(tx, &execution)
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
    let tx = crate::test_support::write(&mut db)?;
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    let to = side("codex", None, IntegrationKind::Codex);
    record(&tx, &space(), &from, &to);
    let execution = ExecutionId::from("codex-run".to_owned());
    started(&tx, &space(), &execution, &AgentSessionId::from("after"))?;
    tx.commit()?;
    // A later session of the same agent starts nothing.
    let tx = crate::test_support::write(&mut db)?;
    started(&tx, &space(), &execution, &AgentSessionId::from("later"))?;
    tx.commit()?;
    let db = &crate::test_support::write(&mut db)?;

    let continued = continued_from(&db.state(), &space());
    assert_eq!(continued.len(), 1);
    assert_eq!(continued[&AgentSessionId::from("after")], from);
    let events: Vec<_> = (crate::test_support::journal::records(db, &space())?.into_iter())
        .filter(|(kind, _)| kind == "converted")
        .map(|(_, record)| record)
        .collect();
    let [event] = events.as_slice() else {
        panic!("one converted event: {events:?}");
    };
    assert_eq!(
        event["handoff"],
        serde_json::json!({
            "from": {"agent": "claude", "session": "before", "integration": "claude"},
            "to": {"agent": "codex", "session": "after", "integration": "codex"},
        })
    );
    assert_eq!(event.get("worktree"), None);
    let details: shoal_protocol::events::EventDetails = serde_json::from_value(event.clone())?;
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
    let db = &crate::test_support::write(&mut db)?;
    running(db, "claude-run", "claude")?;
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    record(
        db,
        &space(),
        &from,
        &side("codex", None, IntegrationKind::Codex),
    );
    let claude = ExecutionId::from("claude-run".to_owned());
    started(db, &space(), &claude, &AgentSessionId::from("other"))?;
    assert!(continued_from(&db.state(), &space()).is_empty());
    Ok(())
}

#[test]
fn a_new_handoff_drops_one_that_never_started_a_session() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db)?;
    let claude = side("claude", Some("before"), IntegrationKind::Claude);
    let gemini = side("gemini", None, IntegrationKind::None);
    record(db, &space(), &claude, &gemini);
    record(
        db,
        &space(),
        &claude,
        &side("codex", None, IntegrationKind::Codex),
    );
    let agents: Vec<_> = (db.state().all::<HandoffKind>())
        .map(|handoff| handoff.to.agent.to_string())
        .collect();
    assert_eq!(agents, ["codex"]);
    Ok(())
}

#[test]
fn forgetting_a_space_deletes_its_handoffs_alone() -> Result<()> {
    let mut db = chat()?;
    let db = &crate::test_support::write(&mut db)?;
    let other = SpaceId::from("other".to_owned());
    let from = side("claude", Some("before"), IntegrationKind::Claude);
    let to = side("codex", None, IntegrationKind::Codex);
    for space in [space(), other.clone()] {
        record(db, &space, &from, &to);
    }
    forget(db, &space());
    let left: Vec<SpaceId> = (db.state().all::<HandoffKind>())
        .map(|handoff| handoff.space_id.clone())
        .collect();
    assert_eq!(left, [other]);
    Ok(())
}
