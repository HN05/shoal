use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

states! {
    Availability {
        AlwaysOn => "always_on",
        Intermittent => "intermittent",
    }
}

states! {
    #[derive(Default)]
    AvailabilitySetting {
        #[default]
        Auto => "auto",
        AlwaysOn => "always_on",
        Intermittent => "intermittent",
    }
}

impl AvailabilitySetting {
    pub fn set(self) -> Option<Availability> {
        match self {
            Self::Auto => None,
            Self::AlwaysOn => Some(Availability::AlwaysOn),
            Self::Intermittent => Some(Availability::Intermittent),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum AvailabilityReason {
    Set,
    /// The hub has seen the machine for less than a day, and goes by
    /// whether it has a battery, none while it never said.
    New {
        battery: Option<bool>,
    },
    /// The share of the last week the machine was connected, in whole
    /// percent, not counting short gaps.
    Connected {
        percent: u8,
    },
}

impl fmt::Display for AvailabilityReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Set => f.write_str("set"),
            Self::New {
                battery: Some(true),
            } => f.write_str("new, battery"),
            Self::New {
                battery: Some(false),
            } => f.write_str("new, no battery"),
            Self::New { battery: None } => f.write_str("new"),
            Self::Connected { percent } => write!(f, "connected {percent}% of 7 days"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Classified {
    pub availability: Availability,
    #[serde(flatten)]
    pub reason: AvailabilityReason,
}

impl fmt::Display for Classified {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.availability, self.reason)
    }
}

/// What a machine tells the hub of itself when its link opens, and again
/// when its setting or its agent tools change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Description {
    pub battery: bool,
    pub availability: AvailabilitySetting,
    pub takeover_after_minutes: super::dark::TakeoverAfter,
}

#[cfg(test)]
mod tests;
