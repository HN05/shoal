//! The agents' operations kind, which records where each multi-step
//! operation on a space's agent stands, so that it resumes after a restart.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::restarts::record::RestartRecord;

shoal_states::states! {
    /// The kinds of operation on a space's agent.
    AgentOperationKind {
        /// The agent restarts, as `shoal restart` asked.
        Restart => "restart",
    }
}

shoal_store::operations_kind! {
    /// The operations on spaces' agents, each of which goes with its space.
    pub AgentOperations(SpaceId, AgentOperationKind, AgentOperation) kind agent_operations;
    subjects = kind(shoal_store::space_records::SpaceKind);
    schema = crate::SCHEMA;
    writer = AgentOperationWriter;
    samples = crate::restarts::record::tests::operations();
}

/// The record of an operation on a space's agent, one variant by kind. Its
/// operation keeps its kind beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AgentOperation {
    Restart(RestartRecord),
}

impl AgentOperation {
    /// The kind of its operation.
    pub fn kind(&self) -> AgentOperationKind {
        match self {
            Self::Restart(_) => AgentOperationKind::Restart,
        }
    }
}
