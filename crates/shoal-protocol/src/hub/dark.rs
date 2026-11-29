//! What a machine tells the hub as it may go dark: how long to wait for it,
//! and the packages that lag as it goes.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::time::UnixTime;

/// `[machine] takeover_after_minutes`: how long the hub waits for a machine
/// that went dark to come back before it takes its spaces over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TakeoverAfter(u32);

impl TakeoverAfter {
    pub fn from_minutes(minutes: u32) -> Self {
        Self(minutes)
    }

    pub fn minutes(self) -> u32 {
        self.0
    }

    pub fn duration(self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.0) * 60)
    }
}

impl Default for TakeoverAfter {
    fn default() -> Self {
        Self(15)
    }
}

/// A space whose package the hub keeps lacks changes as its machine goes
/// dark: since when, none where the machine cannot tell, as one that
/// keeps no packages current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lagging {
    pub space: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<UnixTime>,
}

impl Lagging {
    /// This lag with its time on the hub's clock, as `clocks` carry it over.
    pub fn on_hub_clock(self, clocks: Clocks) -> Self {
        Self {
            since: self.since.map(|since| clocks.on_hub(since)),
            ..self
        }
    }
}

/// When a machine sent a call, by its own clock, and when the hub took
/// it, by the hub's: what carries the times the call names over to the
/// hub's clock, so a machine whose clock differs from the hub's names the
/// same moments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clocks {
    pub sent: UnixTime,
    pub received: UnixTime,
}

impl Clocks {
    /// `time`, on the machine's clock no later than it sent the call, as
    /// the hub's clock reads it.
    pub fn on_hub(self, time: UnixTime) -> UnixTime {
        self.received - self.sent.duration_since(time)
    }
}

#[cfg(test)]
mod tests;
