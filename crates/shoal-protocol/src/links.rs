use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    alerts::Alert,
    approvals::ApprovalRequest,
    forge::{items::item::Opened, updates::Update},
    processes::Leftover,
};

pub mod issue;
pub mod pr;
pub mod revert;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OpenOutcome {
    Proposed(Proposed),
    /// Boxed, as the larger by far.
    Opened(Box<Opened>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Linked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Unlinked {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PushOutcome {
    Direct,
    Proposed(Proposed),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct BranchPush {
    pub held: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Proposed {
    pub proposed: Box<ApprovalRequest>,
    /// What the proposal leaves undone, such as the blockers of an issue
    /// that is not open yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Updates {
    pub updates: Vec<Update>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<Alert>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leftovers: Vec<Leftover>,
    /// How far, in bytes, the agent's own memory rose during its latest
    /// tool call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_directly: Option<u64>,
    pub timed_out: bool,
    #[serde(default)]
    pub superseded: bool,
}
