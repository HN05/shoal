use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{
    acquisition::{NotAcquired, Released},
    one_of,
    overviews::{WorkspaceOverview, WorkspaceOverviewResult},
};
use shoal_protocol::{
    containers::ContainerOverview,
    model::{PortOverview, PortSuggestion, Workspace},
    resources::Overview,
    sim::SimulatorOverview,
};
use shoal_selectors::LeaseKind;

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

impl Held {
    /// Its kind and what names it after its kind in a path.
    pub fn path(&self) -> (LeaseKind, Option<String>) {
        match self {
            Self::Port { name } => (LeaseKind::Ports, Some(name.clone())),
            Self::Sim { name } => (LeaseKind::Sims, Some(name.clone())),
            Self::Containers => (LeaseKind::Containers, None),
            Self::Resource { pool, name } => (LeaseKind::Resources, Some(format!("{pool}/{name}"))),
            Self::Repo { pool, name } => (LeaseKind::Repos, Some(format!("{pool}/{name}"))),
            Self::Secret { name } => (LeaseKind::Secrets, Some(name.clone())),
        }
    }
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.path() {
            (kind, Some(name)) => write!(f, "{kind}/{name}"),
            (kind, None) => kind.fmt(f),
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
    pub enum ReleaseOutcome {
        Leases(Releases),
        Thread(Released),
    }
}

// The last fits most, so it stays last.
one_of! {
    pub enum Acquired {
        Thread(ThreadHeld),
        Containers(shoal_protocol::containers::Containers),
        Resource(shoal_protocol::resources::ResourceLease),
        Simulator(shoal_protocol::sim::Simulator),
        Suggested(Suggested),
        Port(shoal_protocol::model::PortReservation),
        Secret(shoal_protocol::secrets::SecretGrant),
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
    }
}
