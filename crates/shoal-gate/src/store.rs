use crate::config::gate::GateRules;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::agent::Agent;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{approvals::GateVerdict, time::UnixTime};

shoal_store::stored_record! {
    SessionRecord(StoredSession) in gate_subject_sessions.record;
    schema = crate::SCHEMA;
    samples = tests::sessions();
}

shoal_store::stored_record! {
    VerdictRecord(StoredVerdict) in gate_action_verdicts.record;
    schema = crate::SCHEMA;
    samples = tests::verdicts();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredSession {
    agent: Agent,
    rules: Rules,
    session: AgentSessionId,
    seen: Option<String>,
    updated_at: UnixTime,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredVerdict {
    reason: String,
    created_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub agent: Agent,
    pub rules: Rules,
    pub session: AgentSessionId,
    pub seen: Option<String>,
}

/// What a session's row keeps of the [`GateRules`] its opening gave it,
/// which a session resumes only while they hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    instructions: Vec<String>,
    escalate: Vec<String>,
}

impl Rules {
    pub fn of(rules: &GateRules) -> Self {
        let GateRules {
            instructions,
            escalate,
        } = rules.clone();
        Self {
            instructions,
            escalate,
        }
    }
}

pub fn session(db: &Connection, space: &SpaceId, subject: &str) -> Result<Option<Session>> {
    let stored = db
        .query_row(
            "SELECT record FROM gate_subject_sessions WHERE space_id=?1 AND subject=?2",
            params![space, subject],
            |row| row.get::<_, Json<SessionRecord>>(0),
        )
        .optional()?;
    Ok(stored.map(|stored| {
        let StoredSession {
            agent,
            rules,
            session,
            seen,
            updated_at: _,
        } = stored.into_inner();
        Session {
            agent,
            rules,
            session,
            seen,
        }
    }))
}

pub fn save_session(
    db: &Write<'_>,
    space: &SpaceId,
    subject: &str,
    session: &Session,
    now: UnixTime,
) -> Result<()> {
    let Session {
        agent,
        rules,
        session,
        seen,
    } = session.clone();
    let stored = StoredSession {
        agent,
        rules,
        session,
        seen,
        updated_at: now,
    };
    db.execute(
        "INSERT INTO gate_subject_sessions(space_id,subject,record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id,subject) DO UPDATE SET record=?3",
        params![space, subject, Json::<SessionRecord>::new(stored)],
    )?;
    Ok(())
}

pub fn record_verdict(
    db: &Write<'_>,
    space: &SpaceId,
    action: &str,
    verdict: GateVerdict,
    reason: &str,
    now: UnixTime,
) -> Result<()> {
    let stored = StoredVerdict {
        reason: reason.to_owned(),
        created_at: now,
    };
    db.execute(
        "INSERT INTO gate_action_verdicts(space_id,action,verdict,record) VALUES (?1,?2,?3,?4)",
        params![
            space,
            action,
            verdict.as_str(),
            Json::<VerdictRecord>::new(stored)
        ],
    )?;
    Ok(())
}

pub fn denials(db: &Connection, space: &SpaceId, action: &str) -> Result<(u32, String)> {
    let mut statement = db.prepare(
        "SELECT record FROM gate_action_verdicts
         WHERE space_id=?1 AND action=?2 AND verdict='deny' ORDER BY id",
    )?;
    let reasons = statement.query_map(params![space, action], |row| {
        Ok(row.get::<_, Json<VerdictRecord>>(0)?.into_inner().reason)
    })?;
    let reasons = reasons.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((
        reasons.len() as u32,
        reasons.last().cloned().unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests;
