use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{
    acquisition::NotAcquired,
    one_of,
    overviews::{WorkspaceOverview, WorkspaceOverviewResult},
};
use shoal_protocol::{
    containers::ContainerOverview,
    model::{PortOverview, PortSuggestion, Workspace},
    resources::Overview,
    sim::SimulatorOverview,
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Leases {
    pub workspace: Workspace,
    pub ports: PortOverview,
    pub simulators: SimulatorOverview,
    pub containers: ContainerOverview,
    pub resources: Overview,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Held {
    Port { name: String },
    Sim { name: String },
    Containers,
    Resource { pool: String, name: String },
    Repo { pool: String, name: String },
    Secret { name: String },
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Port { name } => write!(f, "port {name}"),
            Self::Sim { name } => write!(f, "simulator {name}"),
            Self::Containers => write!(f, "containers"),
            Self::Resource { pool, name } => write!(f, "resource {pool}/{name}"),
            Self::Repo { pool, name } => write!(f, "repo {pool}/{name}"),
            Self::Secret { name } => write!(f, "secret {name}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Releases {
    pub released: Vec<Held>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Suggested {
    #[serde(flatten)]
    pub suggestion: PortSuggestion,
    pub reserved: bool,
}

/// A thread the caller's hold keeps, with every hold on it, oldest first.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHeld {
    pub thread: shoal_protocol::item_numbers::ItemNumber,
    pub holds: Vec<shoal_protocol::threads::ThreadHold>,
}

one_of! {
    pub enum HoldAcquired {
        Held(shoal_protocol::model::SpaceHold),
        ThreadHeld(ThreadHeld),
        Refused(NotAcquired),
    }
}

one_of! {
    pub enum PortAcquired {
        Reserved(shoal_protocol::model::PortReservation),
        Suggested(Suggested),
    }
}

one_of! {
    pub enum SimulatorAcquired {
        Leased(shoal_protocol::sim::Simulator),
        Refused(NotAcquired),
    }
}

one_of! {
    pub enum ContainersAcquired {
        Started(shoal_protocol::containers::Containers),
        Suggested(Suggested),
    }
}

one_of! {
    pub enum ResourceAcquired {
        Leased(shoal_protocol::resources::ResourceLease),
        Refused(NotAcquired),
    }
}

one_of! {
    pub enum SecretAcquired {
        Granted(shoal_protocol::secrets::SecretGrant),
        Refused(NotAcquired),
    }
}

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum LeaseListing {
        Leases(Leases),
        EveryLeases(Vec<WorkspaceOverviewResult<Leases>>),
        Ports(shoal_protocol::model::PortOverview),
        EveryPorts(Vec<WorkspaceOverviewResult<shoal_protocol::model::PortOverview>>),
        Simulators(shoal_protocol::sim::SimulatorOverview),
        EverySimulators(Vec<WorkspaceOverviewResult<shoal_protocol::sim::SimulatorOverview>>),
        Containers(shoal_protocol::containers::ContainerOverview),
        EveryContainers(Vec<WorkspaceOverviewResult<shoal_protocol::containers::ContainerOverview>>),
        Resources(shoal_protocol::resources::Overview),
        EveryResources(Vec<WorkspaceOverviewResult<WorkspaceOverview>>),
        Holds(Vec<shoal_protocol::model::SpaceHold>),
        SpaceHolds(Vec<shoal_protocol::model::Space>),
    }
}
