use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfExecution};
use crate::state::ExecutionState;

shoal_store::stored_record! {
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

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Registration {
    /// The token a command reattaches with: setup and merge hold daemon
    /// gates that a restart releases, so they keep none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_token: Option<ScopeToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stops_with_daemon: bool,
    /// The earliest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restarted_from: Vec<ExecutionId>,
}

pub fn record(tx: &Write<'_>, id: &ExecutionId, registration: Registration) {
    if registration != Registration::default() {
        put(tx, id, registration);
    }
}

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

pub fn restarted_from(state: &State) -> HashMap<ExecutionId, Vec<ExecutionId>> {
    (state.all::<RegistrationKind>())
        .filter(|stored| !stored.registration.restarted_from.is_empty())
        .map(|stored| {
            let from = stored.registration.restarted_from.clone();
            (stored.execution_id.clone(), from)
        })
        .collect()
}

pub fn get(state: &State, id: &ExecutionId) -> Registration {
    (state.get::<RegistrationKind>(&Key::new(id.as_str())))
        .map(|stored| stored.registration.clone())
        .unwrap_or_default()
}

pub fn stopping_with_daemon(state: &State) -> HashMap<ExecutionId, SpaceId> {
    let registered = state.all::<RegistrationKind>();
    (registered.filter(|stored| stored.registration.stops_with_daemon))
        .filter_map(|stored| shoal_store::executions::get(state, &stored.execution_id))
        .filter(|execution| execution.state != ExecutionState::Unknown)
        .map(|execution| (execution.id.clone(), execution.space_id.clone()))
        .collect()
}
