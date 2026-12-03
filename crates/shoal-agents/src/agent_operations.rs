//! The agents' operations table, which records where each multi-step
//! operation on a space's agent stands, so that it resumes after a restart.
//! [`docs/design/daemon.md`](../../../../docs/design/daemon.md#operations-recorded-in-the-store)
//! says when a workflow keeps one.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::operations::OperationsTable;

use crate::restarts::record::RestartRecord;

shoal_states::states! {
    /// The kinds of operation on a space's agent.
    AgentOperationKind {
        /// The agent restarts, as `shoal restart` asked.
        Restart => "restart",
    }
}

/// The table, which the agents schema holds.
pub enum AgentOperations {}

impl OperationsTable for AgentOperations {
    const TABLE: &'static str = "agent_operations";
    type Subject = SpaceId;
    type Kind = AgentOperationKind;
    type Record = AgentOperationRecord;
}

/// The record of an operation on a space's agent, one variant by kind. Its
/// operation keeps its kind in a column.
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

shoal_store::stored_record! {
    /// The record of an operation on a space's agent.
    pub AgentOperationRecord(AgentOperation) in agent_operations.record;
    schema = crate::SCHEMA;
    samples = crate::restarts::record::tests::samples();
}
