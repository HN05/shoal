use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use std::collections::BTreeSet;

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentResume {
    /// Resume only these executions, as `--execution` picks one or a move
    /// stopped them, with the space's stopped commands. It continues no
    /// interrupted turn or failed launch. Empty resumes everything the space
    /// saved.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub executions: BTreeSet<ExecutionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// The resume names this space alone, so a last session, which holds no
    /// heavy slot, continues at once. A scoped caller needs a `skip_queue`
    /// permission that starts past the limits without asking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<crate::config::permissions::PermissionChange>,
    /// The environment a restore starts with, which places it on the host
    /// server of the caller's terminal.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ResumeOutcome {
    Continued {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
    },
    Queued {
        entries: Vec<crate::model::QueueEntry>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        commands: Vec<Vec<String>>,
    },
    Commands {
        commands: Vec<Vec<String>>,
    },
    /// A stopped start waits in the hub's pool for a machine again.
    Pooled,
    Nothing {
        reason: String,
    },
}
