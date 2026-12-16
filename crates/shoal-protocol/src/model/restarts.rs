use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRestart {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wait: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    /// One at a time with the other sequential restarts the daemon holds,
    /// each at least the admission stagger after the previous start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sequential: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<crate::config::permissions::PermissionChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RestartOutcome {
    Restarted {
        agent: crate::agent::Agent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<crate::sessions::Origin>,
    },
    Waits {
        agent: crate::agent::Agent,
        waits: RestartWait,
    },
    Skipped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
        reason: String,
    },
    /// No agent the request may restart runs in the space: none runs, only
    /// ones protection stopped, or another agent than the one it named.
    Absent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<crate::agent::Agent>,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RestartWait {
    Turn,
    Line,
    /// The stopped agent's remaining processes to exit, which `issue` keeps
    /// from being proven, until the user ends them.
    Processes {
        issue: String,
    },
}
