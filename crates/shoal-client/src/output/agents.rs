use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::space_names::SpaceName;

use crate::output::{batch::Failure, one_of};
use shoal_protocol::{model::QueueEntry, processes::Stopped};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Agent {
    pub space: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<shoal_protocol::agent::Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceStopped {
    /// Whether its processes stopped; false for a CI job's workspace, whose
    /// run the forge was asked to cancel instead.
    pub stopped: bool,
    pub saved: bool,
    pub other_processes: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<QueueEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_run: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoppedSpaces {
    pub stopped: Vec<SpaceName>,
    pub failed: Vec<Failure>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<QueueEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled_runs: Vec<CancelledRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CancelledRun {
    pub workspace: SpaceName,
    pub run: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoppedProcesses {
    pub stopped: Vec<Stopped>,
    pub failed: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Interrupted {
    pub interrupted: Vec<Agent>,
    pub failed: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Restarted {
    pub restarted: Vec<RestartedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<PendingAgent>,
    pub failed: Vec<Failure>,
    pub skipped: Vec<Skipped>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestartedAgent {
    pub space: SpaceName,
    pub agent: Option<shoal_protocol::agent::Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<shoal_protocol::sessions::Origin>,
    /// The options of the pending restart this one replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded: Option<shoal_protocol::model::AgentRestart>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CancelledRestarts {
    pub cancelled: Vec<RestartSpace>,
    pub unrecorded: Vec<RestartSpace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestartSpace {
    pub space: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PendingAgent {
    pub space: SpaceName,
    pub agent: shoal_protocol::agent::Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub waits: shoal_protocol::model::RestartWait,
    /// The options of the pending restart this one replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded: Option<shoal_protocol::model::AgentRestart>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Skipped {
    pub space: SpaceName,
    pub agent: Option<shoal_protocol::agent::Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub reason: String,
}

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Stop {
        Spaces(StoppedSpaces),
        Processes(StoppedProcesses),
        Space(SpaceStopped),
        Removed(shoal_protocol::model::QueueEntry),
    }
}

one_of! {
    pub enum Restart {
        Restarted(Restarted),
        Cancelled(CancelledRestarts),
    }
}
