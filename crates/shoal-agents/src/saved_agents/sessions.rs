//! The rows of `agent_sessions`: the session each running agent's hooks
//! report, and what an agent restored from a saved one carries until they
//! report one of its own.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::execution::recovery::{Carried, SavedValue};

shoal_store::stored_record! {
    /// A running agent's session, as its hooks reported it or as it
    /// carries it from the agent it restored.
    pub AgentSessionRecord(SessionDetails) in agent_sessions.record;
    schema = crate::migrations::SCHEMA;
    samples = tests::samples();
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SessionDetails {
    /// The session its hooks last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reported: Option<AgentSessionId>,
    /// What it carries from the saved agent it restored, until they report
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carried: Option<CarriedDetails>,
}

/// What a restored agent carries, as [`Carried`] says.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct CarriedDetails {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copied: Option<shoal_protocol::executions::Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff: Option<shoal_protocol::executions::HandoffBrief>,
}

impl From<Carried> for CarriedDetails {
    fn from(carried: Carried) -> Self {
        let Carried {
            session,
            moved,
            copied,
            converted,
            handoff,
        } = carried;
        Self {
            session,
            moved,
            copied,
            converted,
            handoff,
        }
    }
}

impl From<CarriedDetails> for Carried {
    fn from(carried: CarriedDetails) -> Self {
        let CarriedDetails {
            session,
            moved,
            copied,
            converted,
            handoff,
        } = carried;
        Self {
            session,
            moved,
            copied,
            converted,
            handoff,
        }
    }
}

fn read(db: &Connection, execution: &ExecutionId) -> Result<Option<SessionDetails>> {
    let row = db
        .query_row(
            "SELECT record FROM agent_sessions WHERE execution_id=?1",
            [execution],
            |row| row.get::<_, Json<AgentSessionRecord>>(0),
        )
        .optional()?;
    Ok(row.map(Json::into_inner))
}

fn write(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    details: SessionDetails,
) -> Result<()> {
    if !shoal_store::exists(tx, "SELECT 1 FROM spaces WHERE id=?1", [space])? {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO agent_sessions(execution_id,space_id,record) VALUES (?1,?2,?3)
         ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![execution, space, Json::<AgentSessionRecord>::new(details)],
    )?;
    Ok(())
}

/// Record `session`, which the hooks of the agent `execution` runs in
/// `space` report, writing only a change; whether it changed.
pub fn report(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    session: &AgentSessionId,
) -> Result<bool> {
    let details = read(tx, execution)?.unwrap_or_default();
    if details.reported.as_ref() == Some(session) {
        return Ok(false);
    }
    let details = SessionDetails {
        reported: Some(session.clone()),
        ..details
    };
    write(tx, (space, execution), details)?;
    Ok(true)
}

/// Keep `carried`, what the saved agent the agent `execution` restores in
/// `space` carries, until its hooks report a session.
pub fn carry(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    carried: Carried,
) -> Result<()> {
    let details = read(tx, execution)?.unwrap_or_default();
    let carried = Some(carried.into());
    write(
        tx,
        (space, execution),
        SessionDetails { carried, ..details },
    )
}

/// Keep, for the agent `execution` of `space`, what the first saved agent
/// of `restored_from` there carries, until its hooks report a session.
pub fn carry_restored(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    restored_from: &[ExecutionId],
) -> Result<()> {
    for restored in restored_from {
        let Some(entry) = super::rows::of_execution_in(tx, space, restored)? else {
            continue;
        };
        let carried = match entry.value {
            SavedValue::Stopped(record) => Carried::of_record(&record),
            SavedValue::LastSession(last) => Carried::of_last_session(&last),
            SavedValue::Command(_) => continue,
        };
        return carry(tx, (space, execution), carried);
    }
    Ok(())
}

/// The session the agent `execution` continues: the one its hooks
/// reported, else what it carries from the saved agent it restored.
pub fn continued(db: &Connection, execution: &ExecutionId) -> Result<Carried> {
    let Some(details) = read(db, execution)? else {
        return Ok(Carried::default());
    };
    Ok(match details.reported {
        Some(session) => Carried {
            session: Some(session),
            ..Carried::default()
        },
        None => details.carried.map(Carried::from).unwrap_or_default(),
    })
}

/// The sessions the space's running agents continue.
pub fn of_space(db: &Connection, space: &SpaceId) -> Result<Vec<AgentSessionId>> {
    let mut statement = db.prepare("SELECT execution_id FROM agent_sessions WHERE space_id=?1")?;
    let executions = statement.query_map([space], |row| row.get::<_, ExecutionId>(0))?;
    let mut sessions = Vec::new();
    for execution in executions {
        sessions.extend(continued(db, &execution?)?.session);
    }
    Ok(sessions)
}

/// Forget the sessions of the space's agents.
pub fn forget_space(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute("DELETE FROM agent_sessions WHERE space_id=?1", [space])?;
    Ok(())
}

/// Forget the session of an execution that has ended, and what it carried.
pub fn forget(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    tx.execute(
        "DELETE FROM agent_sessions WHERE execution_id=?1",
        [execution],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
