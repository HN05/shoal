use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{keep_awake::KeepAwake, time::UnixTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Caffeine {
    pub since: UnixTime,
    pub level: KeepAwake,
    pub ends: CaffeineEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaffeineEnd {
    At(UnixTime),
    NextWake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeepAwakeState {
    pub configured: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caffeine: Option<Caffeine>,
}

impl KeepAwakeState {
    pub fn in_effect(&self) -> KeepAwake {
        self.caffeine
            .map_or(self.configured, |caffeine| caffeine.level)
    }
}
