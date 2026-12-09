use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::permissions::PermissionKey;

/// A question the daemon asks of a caller and a space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    /// Whether the caller sees the space and what it holds.
    Read,
    /// Whether the caller acts on the space and changes it.
    Control,
}

impl Question {
    pub const ALL: [Self; 2] = [Self::Read, Self::Control];

    /// The permission that governs the question for a space outside the
    /// caller's subtree.
    pub fn key(self) -> PermissionKey {
        match self {
            Self::Read => PermissionKey::ReadAnySpace,
            Self::Control => PermissionKey::ControlAnySpace,
        }
    }

    /// The question whose approvals `key` governs, if any.
    pub fn of_key(key: PermissionKey) -> Option<Self> {
        Self::ALL.into_iter().find(|question| question.key() == key)
    }
}

#[cfg(test)]
mod tests;
