//! What an execution registered with that only shoal-agents reads: the scope
//! token a command reattaches with, the agent execution that ran it, whether
//! its wrapper stops with the daemon, and the executions its agent ran as
//! before restarts started it in new wrappers.
use std::collections::HashMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::kinds::Reference;
use shoal_store::{Key, Read, State, Write};

use crate::kind_references::{self, OfExecution};
use crate::state::ExecutionState;

shoal_store::stored_record! {
    /// What an execution registered with, kept while it is recorded.
    pub(crate) RegistrationKind(StoredRegistration) kind execution_registrations {
        const REFERENCES: &'static [Reference<StoredRegistration>] =
            &[kind_references::execution()];

        fn key(registration: &StoredRegistration) -> Key {
            Key::new(registration.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = RegistrationWriter;
    samples = (["command", "agent", "setup", "restarted"].into_iter().zip(registrations()))
        .map(|(execution, registration)| StoredRegistration {
            execution_id: execution.into(),
            registration,
        })
        .collect();
}

/// A registration's record: its execution and what it registered with.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRegistration {
    execution_id: ExecutionId,
    #[serde(flatten)]
    registration: Registration,
}

impl OfExecution for StoredRegistration {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

/// Registrations that take every part of their shape.
#[cfg(test)]
fn registrations() -> Vec<Registration> {
    vec![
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
    ]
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
pub fn record(tx: &Write<'_>, id: &ExecutionId, registration: Registration) {
    if registration != Registration::default() {
        put(tx, id, registration);
    }
}

/// Record that the agent of the execution `id` ran as `restarted_from`
/// before restarts started it in new wrappers.
pub fn record_restarted_from(tx: &Write<'_>, id: &ExecutionId, restarted_from: Vec<ExecutionId>) {
    let registration = Registration {
        restarted_from,
        ..get(&tx.state(), id)
    };
    put(tx, id, registration);
}

fn put(tx: &Write<'_>, id: &ExecutionId, registration: Registration) {
    let execution_id = id.clone();
    let stored = StoredRegistration {
        execution_id,
        registration,
    };
    tx.put(&RegistrationWriter::new(), stored);
}

/// The executions each recorded agent execution ran as before restarts
/// started its agent in new wrappers, for those a restart started.
pub fn restarted_from(state: &State) -> HashMap<ExecutionId, Vec<ExecutionId>> {
    (state.all::<RegistrationKind>())
        .filter(|stored| !stored.registration.restarted_from.is_empty())
        .map(|stored| {
            let from = stored.registration.restarted_from.clone();
            (stored.execution_id.clone(), from)
        })
        .collect()
}

/// What the execution `id` registered with.
pub fn get(state: &State, id: &ExecutionId) -> Registration {
    (state.get::<RegistrationKind>(&Key::new(id.as_str())))
        .map(|stored| stored.registration.clone())
        .unwrap_or_default()
}

/// The executions in a connected phase whose wrapper stops with the
/// daemon, with their spaces.
pub fn stopping_with_daemon(db: &Read<'_>) -> Result<HashMap<ExecutionId, SpaceId>> {
    let mut stopping = HashMap::new();
    let registered = db.state().all::<RegistrationKind>();
    for stored in registered.filter(|stored| stored.registration.stops_with_daemon) {
        let execution = shoal_store::find_execution(db.state(), &stored.execution_id)?;
        if let Some(execution) = execution.filter(|e| e.state != ExecutionState::Unknown) {
            stopping.insert(execution.id, execution.space_id);
        }
    }
    Ok(stopping)
}
