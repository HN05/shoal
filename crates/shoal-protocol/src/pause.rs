use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::time::UnixTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Paused {
    pub since: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unpaused {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_since: Option<UnixTime>,
}
