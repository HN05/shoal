use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A report to the terminal through the Program Status Protocol (OSC 7501),
/// which replaces the one before it whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProgramStatus {
    #[serde(flatten)]
    pub state: ProgramState,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "StatusSource::is_shoal_records")]
    pub source: StatusSource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusSource {
    #[default]
    ShoalRecords,
    AgentHooksTurn,
}

impl StatusSource {
    fn is_shoal_records(&self) -> bool {
        *self == Self::ShoalRecords
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProgramState {
    Idle,
    Working {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<u8>,
    },
    Blocked {
        kind: Waits,
    },
    Done,
    Error,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Waits {
    Permission,
    Question,
}
