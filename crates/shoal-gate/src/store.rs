use crate::config::gate::GateRules;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::space_records::SpaceKind;
use shoal_store::{Key, State, Write, kind_ids};

use crate::agent::Agent;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{approvals::GateVerdict, time::UnixTime};

shoal_store::stored_record! {
    /// The gate's session for a subject of a space, which its next request
    /// on the subject resumes.
    pub(crate) SessionKind(StoredSession) kind gate_subject_sessions {
        const REFERENCES: &'static [Reference<StoredSession>] = &[Reference::kind::<SpaceKind>(
            "space",
            |session| Some(Key::new(session.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(session: &StoredSession) -> Key {
            session_key(&session.space_id, &session.subject)
        }

        fn space(session: &StoredSession) -> Option<SpaceId> {
            Some(session.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = SessionWriter;
    samples = tests::sessions();
}

shoal_store::stored_record! {
    /// A verdict the gate gave on an action of a space.
    pub(crate) VerdictKind(StoredVerdict) kind gate_action_verdicts {
        const REFERENCES: &'static [Reference<StoredVerdict>] = &[Reference::kind::<SpaceKind>(
            "space",
            |verdict| Some(Key::new(verdict.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredVerdict>] = &[BY_ACTION];

        fn key(verdict: &StoredVerdict) -> Key {
            verdict_key(verdict.id)
        }

        fn space(verdict: &StoredVerdict) -> Option<SpaceId> {
            Some(verdict.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = VerdictWriter;
    samples = tests::verdicts();
}

/// The verdicts on each action of a space.
const BY_ACTION: Index<StoredVerdict> = Index {
    name: "by_action",
    key: |verdict| Some(action_key(&verdict.space_id, &verdict.action)),
};

fn session_key(space: &SpaceId, subject: &str) -> Key {
    Key::of(&[space.as_str(), subject])
}

/// A verdict's key, padded so that keys sort as the IDs do.
fn verdict_key(id: i64) -> Key {
    Key::new(format!("{id:020}"))
}

fn action_key(space: &SpaceId, action: &str) -> Key {
    Key::of(&[space.as_str(), action])
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSession {
    space_id: SpaceId,
    subject: String,
    agent: Agent,
    rules: Rules,
    session: AgentSessionId,
    seen: Option<String>,
    updated_at: UnixTime,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredVerdict {
    id: i64,
    space_id: SpaceId,
    action: String,
    verdict: GateVerdict,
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

pub fn session(state: &State, space: &SpaceId, subject: &str) -> Option<Session> {
    let stored = state.get::<SessionKind>(&session_key(space, subject))?;
    let StoredSession {
        agent,
        rules,
        session,
        seen,
        ..
    } = stored;
    Some(Session {
        agent: agent.clone(),
        rules: rules.clone(),
        session: session.clone(),
        seen: seen.clone(),
    })
}

pub fn save_session(
    db: &Write<'_>,
    space: &SpaceId,
    subject: &str,
    session: &Session,
    now: UnixTime,
) {
    let Session {
        agent,
        rules,
        session,
        seen,
    } = session.clone();
    let stored = StoredSession {
        space_id: space.clone(),
        subject: subject.to_owned(),
        agent,
        rules,
        session,
        seen,
        updated_at: now,
    };
    db.put(&SessionWriter::new(), stored);
}

pub fn record_verdict(
    db: &Write<'_>,
    space: &SpaceId,
    action: &str,
    verdict: GateVerdict,
    reason: &str,
    now: UnixTime,
) {
    let writer = VerdictWriter::new();
    let stored = StoredVerdict {
        id: kind_ids::next(db, &writer),
        space_id: space.clone(),
        action: action.to_owned(),
        verdict,
        reason: reason.to_owned(),
        created_at: now,
    };
    db.put(&writer, stored);
}

/// How often the gate denied `action` of `space`, and the reason it gave
/// last.
pub fn denials(state: &State, space: &SpaceId, action: &str) -> (u32, String) {
    let denied: Vec<_> = (state.find::<VerdictKind>(&BY_ACTION, &action_key(space, action)))
        .filter(|verdict| verdict.verdict == GateVerdict::Deny)
        .collect();
    let last = denied.iter().max_by_key(|verdict| verdict.id);
    (
        denied.len() as u32,
        last.map(|verdict| verdict.reason.clone())
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests;
