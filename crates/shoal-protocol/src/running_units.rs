//! The daemon's work that runs now, with what holds it up.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{profile::Activity, slow_units::UnitKind, time::UnixTime};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunningUnit {
    #[serde(flatten)]
    pub unit: UnitName,
    pub started: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<UnitWait>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnitName {
    pub kind: UnitKind,
    pub subject: String,
}

/// A wait for a gate or claim, which orders the daemon's work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UnitWait {
    pub since: UnixTime,
    pub gate: String,
    /// The work that holds it, as far as the daemon knows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_by: Vec<UnitName>,
}

impl From<&Activity> for UnitName {
    fn from(activity: &Activity) -> Self {
        Self {
            kind: activity.kind,
            subject: activity.subject.clone(),
        }
    }
}

impl std::fmt::Display for UnitName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind, self.subject)
    }
}

impl std::fmt::Display for UnitWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.gate)?;
        if self.held_by.is_empty() {
            return Ok(());
        }
        let holders: Vec<String> = self.held_by.iter().map(UnitName::to_string).collect();
        write!(f, ", held by {}", holders.join(" and "))
    }
}
