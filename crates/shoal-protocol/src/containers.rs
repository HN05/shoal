use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;

use crate::acquirers::Acquirer;

states!(
    ContainerRuntime {
        Docker => "docker",
        Podman => "podman",
    }
);

impl ContainerRuntime {
    /// The engines in the order Shoal looks for one on `PATH`.
    pub const ALL: [Self; 2] = [Self::Docker, Self::Podman];
}

states!(
    #[derive(Default)]
    ContainerStart {
        #[default]
        Acquire => "acquire",
        Setup => "setup",
    }
);

states!(
    ContainerState {
        /// Recorded before `compose up`, which has not finished.
        Starting => "starting",
        Running => "running",
        /// Recorded before `compose stop`, which has not finished.
        Stopping => "stopping",
        Stopped => "stopped",
        Failed => "failed",
    }
);

impl ContainerState {
    /// Whether the project may hold containers that run, as a failed `up`
    /// or an unfinished stop may leave some: a lease that keeps the
    /// workspace and ends with its acquirer.
    pub fn active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Stopping | Self::Failed
        )
    }
}

/// What a CI job's runtime creates for the job, by name: what removing
/// the job's containers deletes besides those their labels find.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct JobContainerCreates {
    pub containers: Vec<String>,
    pub volumes: Vec<String>,
    pub networks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct ContainerProject {
    pub workspace_id: SpaceId,
    pub project: String,
    pub runtime: ContainerRuntime,
    /// The Compose file it started from, relative to the worktree.
    pub compose: String,
    pub state: ContainerState,
    pub acquirer: Acquirer,
    pub reason: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct ContainerService {
    pub service: String,
    pub state: String,
    pub ports: Vec<PublishedPort>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct PublishedPort {
    pub target: u16,
    pub published: u16,
    pub protocol: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Containers {
    #[serde(flatten)]
    pub project: ContainerProject,
    pub services: Vec<ContainerService>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services_error: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct ContainerOverview {
    pub projects: Vec<Containers>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ContainerCatalog {
    pub compose: Option<String>,
    pub ports: Vec<String>,
    pub start: ContainerStart,
    pub runtime: Option<ContainerRuntime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}
