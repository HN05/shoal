//! What an execution registered with that only shoal-agents reads: the scope
//! token a command reattaches with, and the agent execution that ran it.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// The scope token and agent execution an execution registered with.
    pub RegistrationRecord(Registration) in execution_registrations.record;
    schema = crate::SCHEMA;
    samples = vec![
        Registration {
            scope_token: Some("token".into()),
            agent_execution: Some("agent".into()),
        },
        Registration::default(),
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
