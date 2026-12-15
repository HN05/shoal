use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{space_names::SpaceName, state::Sleep, time::UnixTime};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WakeTimer {
    pub at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Slept {
    pub space: SpaceName,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub sleep: Option<Sleep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<UnixTime>,
    pub idle_wake_minutes: Option<u64>,
}
