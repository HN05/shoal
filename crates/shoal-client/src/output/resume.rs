use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::space_names::SpaceName;

use super::{restore::Reopened, starts::Started};
use crate::output::{
    agents::{Agent, Skipped},
    batch::Failure,
};
use shoal_protocol::{
    model::{QueueEntry, Space},
    saved::SavedSummary,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoppedCommands {
    pub workspace: SpaceName,
    pub commands: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Queued {
    pub queued: Vec<QueueEntry>,
    pub commands: Vec<StoppedCommands>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopened: Vec<Reopened>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continued: Vec<Agent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<QueuedElsewhere>,
    /// The spaces whose stopped starts it offered to the machines again
    /// from the hub's pool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled: Vec<SpaceName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    pub failed: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueuedElsewhere {
    pub space: SpaceName,
    pub machine: String,
    pub queued: Vec<QueueEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ResumableSpace {
    pub space: Space,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_launch: Option<QueueEntry>,
}

impl ResumableSpace {
    pub fn unfinished(&self) -> bool {
        self.failed_launch.is_some() || self.saved.as_ref().is_some_and(|saved| saved.unfinished)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Resumable {
    pub spaces: Vec<ResumableSpace>,
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Resumed {
        Queued(Queued),
        Commands(StoppedCommands),
        Resumable(Resumable),
        Started(Started),
    }
}
