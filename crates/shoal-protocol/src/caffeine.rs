//! A machine's caffeine: its user putting a `keep_awake` level in effect for
//! a while, whatever the config says.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{keep_awake::KeepAwake, time::UnixTime};

/// The caffeine a machine records, until its end or a later caffeine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Caffeine {
    /// Since when it stands.
    pub since: UnixTime,
    /// The level it puts in effect.
    pub level: KeepAwake,
    /// When it ends; none ends it once the machine next wakes from sleep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<UnixTime>,
}

/// The `keep_awake` level a machine's config sets, and the caffeine that
/// overrides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KeepAwakeState {
    pub configured: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caffeine: Option<Caffeine>,
}

impl KeepAwakeState {
    /// The level in effect.
    pub fn in_effect(&self) -> KeepAwake {
        self.caffeine
            .map_or(self.configured, |caffeine| caffeine.level)
    }
}
