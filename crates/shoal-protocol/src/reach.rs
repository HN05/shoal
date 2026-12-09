use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::permissions::PermissionKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    Read,
    Control,
}

impl Question {
    pub const ALL: [Self; 2] = [Self::Read, Self::Control];

    pub fn key(self) -> PermissionKey {
        match self {
            Self::Read => PermissionKey::ReadAnySpace,
            Self::Control => PermissionKey::ControlAnySpace,
        }
    }

    pub fn of_key(key: PermissionKey) -> Option<Self> {
        Self::ALL.into_iter().find(|question| question.key() == key)
    }
}

#[cfg(test)]
mod tests;
