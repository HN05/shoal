use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type ModeShapes = BTreeMap<String, ModeShape>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeShape {
    /// Whether its agent works in one, whoever opens it.
    pub worktree: bool,
    pub branch: bool,
    pub repository: bool,
    pub weight: crate::placement::snapshot::Weight,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}
