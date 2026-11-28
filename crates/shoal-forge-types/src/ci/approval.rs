//! CI runs a forge holds until a maintainer approves them.

use crate::items::reference::ItemRef;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The runs an approval reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunsApproved {
    pub approved: Vec<String>,
}

/// A run the forge holds for approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitingRun {
    pub url: ItemRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
}
