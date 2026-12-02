//! The gate's records of its sessions and verdicts.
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
    /// The rules a gate session's opening gave it, as its row keeps them.
    RulesRecord(Rules) in gate_sessions.rules;
    schema = crate::SCHEMA;
    samples = tests::rules();
}

/// A subject's saved session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub agent: Agent,
    /// The rules its opening gave it.
    pub rules: Rules,
    pub session: AgentSessionId,
    /// The commit its last verdict saw, for a subject that follows commits.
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

/// The session of `space` for `subject`.
pub fn session(db: &Connection, space: &SpaceId, subject: &str) -> Result<Option<Session>> {
    Ok(db
        .query_row(
            "SELECT agent,rules,session,seen FROM gate_sessions WHERE space_id=?1 AND subject=?2",
            params![space, subject],
            |row| {
                Ok(Session {
                    agent: Agent::unchecked(row.get(0)?),
                    rules: row.get::<_, Json<RulesRecord>>(1)?.into_inner(),
                    session: AgentSessionId::from(row.get::<_, String>(2)?),
                    seen: row.get(3)?,
                })
            },
        )
        .optional()?)
}

/// Keep `session` as the one of `space` for `subject`, in place of any other.
pub fn save_session(
    db: &Write<'_>,
    space: &SpaceId,
    subject: &str,
    session: &Session,
    now: UnixTime,
) -> Result<()> {
    db.execute(
        "INSERT INTO gate_sessions(space_id,subject,agent,rules,session,seen,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(space_id,subject) DO UPDATE SET agent=?3,rules=?4,session=?5,seen=?6,
             updated_at=?7",
        params![
            space,
            subject,
            session.agent.name(),
            Json::<RulesRecord>::new(session.rules.clone()),
            session.session.as_str(),
            session.seen,
            now
        ],
    )?;
    Ok(())
}

/// Record the gate's verdict on `action` of `space`.
pub fn record_verdict(
    db: &Write<'_>,
    space: &SpaceId,
    action: &str,
    verdict: GateVerdict,
    reason: &str,
    now: UnixTime,
) -> Result<()> {
    db.execute(
        "INSERT INTO gate_verdicts(space_id,action,verdict,reason,created_at)
         VALUES (?1,?2,?3,?4,?5)",
        params![space, action, verdict.as_str(), reason, now],
    )?;
    Ok(())
}

/// How many times the gate denied `action` of `space`, failures aside, with
/// the reason of the latest denial.
pub fn denials(db: &Connection, space: &SpaceId, action: &str) -> Result<(u32, String)> {
    Ok(db.query_row(
        "SELECT COUNT(*),COALESCE((SELECT reason FROM gate_verdicts
             WHERE space_id=?1 AND action=?2 AND verdict='deny' ORDER BY id DESC LIMIT 1),'')
         FROM gate_verdicts WHERE space_id=?1 AND action=?2 AND verdict='deny'",
        params![space, action],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

#[cfg(test)]
mod tests;
