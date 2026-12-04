//! What an execution registered with that only shoal-agents reads: the scope
//! token a command reattaches with, the agent execution that ran it, whether
//! its wrapper stops with the daemon, and the executions its agent ran as
//! before restarts started it in new wrappers.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::state::ExecutionState;

shoal_store::stored_record! {
    /// The scope token and agent execution an execution registered with.
    pub RegistrationRecord(Registration) in execution_registrations.record;
    schema = crate::SCHEMA;
    samples = vec![
        Registration {
            scope_token: Some("token".into()),
            agent_execution: Some("agent".into()),
            stops_with_daemon: false,
            restarted_from: Vec::new(),
        },
        Registration::default(),
        Registration {
            scope_token: Some("token".into()),
            agent_execution: None,
            stops_with_daemon: true,
            restarted_from: Vec::new(),
        },
        Registration {
            scope_token: Some("token".into()),
            restarted_from: vec!["first".into(), "second".into()],
            ..Registration::default()
        },
    ];
}

/// What an execution registered with beside its record.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Registration {
    /// The token a command reattaches with: setup and merge hold daemon
    /// gates that a restart releases, so they keep none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_token: Option<ScopeToken>,
    /// The agent execution that ran the command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_execution: Option<ExecutionId>,
    /// Its wrapper stops instead of reattaching when the daemon exits, so
    /// an exit waits for it while it is connected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stops_with_daemon: bool,
    /// The executions its agent ran as before restarts started it in new
    /// wrappers, the earliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restarted_from: Vec<ExecutionId>,
}

/// Record `registration` for the execution `id`, unless it keeps nothing.
pub fn record(tx: &Write<'_>, id: &ExecutionId, registration: Registration) -> Result<()> {
    if registration != Registration::default() {
        tx.execute(
            "INSERT INTO execution_registrations(execution_id,record) VALUES (?1,?2)",
            params![id, Json::<RegistrationRecord>::new(registration)],
        )?;
    }
    Ok(())
}

/// Record that the agent of the execution `id` ran as `restarted_from`
/// before restarts started it in new wrappers.
pub fn record_restarted_from(
    tx: &Write<'_>,
    id: &ExecutionId,
    restarted_from: Vec<ExecutionId>,
) -> Result<()> {
    let registration = Registration {
        restarted_from,
        ..get(tx, id)?
    };
    tx.execute(
        "INSERT INTO execution_registrations(execution_id,record) VALUES (?1,?2)
            ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<RegistrationRecord>::new(registration)],
    )?;
    Ok(())
}

/// The executions each recorded agent execution ran as before restarts
/// started its agent in new wrappers, for those a restart started.
pub fn restarted_from(db: &Connection) -> Result<HashMap<ExecutionId, Vec<ExecutionId>>> {
    let mut statement =
        db.prepare_cached("SELECT execution_id,record FROM execution_registrations")?;
    let rows = statement.query_map([], |row| {
        let registration = row.get::<_, Json<RegistrationRecord>>(1)?.into_inner();
        Ok((row.get(0)?, registration.restarted_from))
    })?;
    let mut restarted = HashMap::new();
    for row in rows {
        let (id, from): (ExecutionId, Vec<ExecutionId>) = row?;
        if !from.is_empty() {
            restarted.insert(id, from);
        }
    }
    Ok(restarted)
}

/// What the execution `id` registered with.
pub fn get(db: &Connection, id: &ExecutionId) -> Result<Registration> {
    let record = db
        .query_row(
            "SELECT record FROM execution_registrations WHERE execution_id=?1",
            [id],
            |row| row.get::<_, Json<RegistrationRecord>>(0),
        )
        .optional()?;
    Ok(record.map(Json::into_inner).unwrap_or_default())
}

/// The executions in a connected phase whose wrapper stops with the
/// daemon, with their spaces.
pub fn stopping_with_daemon(db: &Connection) -> Result<HashMap<ExecutionId, SpaceId>> {
    let mut statement = db.prepare_cached(
        "SELECT e.id,e.space_id,r.record FROM executions e
            JOIN execution_registrations r ON r.execution_id=e.id
            WHERE e.state<>?1",
    )?;
    let rows = statement.query_map([ExecutionState::Unknown], |row| {
        let registration = row.get::<_, Json<RegistrationRecord>>(2)?.into_inner();
        Ok((row.get(0)?, row.get(1)?, registration.stops_with_daemon))
    })?;
    let mut stopping = HashMap::new();
    for row in rows {
        let (id, space, stops) = row?;
        if stops {
            stopping.insert(id, space);
        }
    }
    Ok(stopping)
}
