use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::restarts::record::RestartRecord;

shoal_states::states! {
    AgentOperationKind {
        Restart => "restart",
    }
}

shoal_store::operations_kind! {
    pub AgentOperations(SpaceId, AgentOperationKind, AgentOperation) kind agent_operations;
    subjects = kind(shoal_store::space_records::SpaceKind);
    schema = crate::SCHEMA;
    writer = AgentOperationWriter;
    samples = crate::restarts::record::tests::operations();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AgentOperation {
    Restart(RestartRecord),
}

impl AgentOperation {
    pub fn kind(&self) -> AgentOperationKind {
        match self {
            Self::Restart(_) => AgentOperationKind::Restart,
        }
    }
}
