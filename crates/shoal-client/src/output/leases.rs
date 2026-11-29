//! What `shoal leases` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{
    acquisition::NotAcquired,
    one_of, outputs,
    overviews::{WorkspaceOverview, WorkspaceOverviewResult},
};
use shoal_protocol::{
    containers::ContainerOverview,
    model::{PortOverview, PortSuggestion, Workspace},
    resources::Overview,
    sim::SimulatorOverview,
};

/// Every kind's configuration and leases for one workspace.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Leases {
    pub workspace: Workspace,
    pub ports: PortOverview,
    pub simulators: SimulatorOverview,
    pub containers: ContainerOverview,
    pub resources: Overview,
}

/// One lease or active approval request a workspace holds, named as its
/// release request needs it.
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

/// The leases and active approval requests a release released.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Releases {
    pub released: Vec<Held>,
}

/// A port reservation refused for a conflict, with the port suggested
/// instead.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Suggested {
    #[serde(flatten)]
    pub suggestion: PortSuggestion,
    /// Always false.
    pub reserved: bool,
}

one_of! {
    /// What `shoal acquire hold` prints: the hold, or the approval it waits for.
    pub enum HoldAcquired {
        Held(shoal_protocol::model::SpaceHold),
        Refused(NotAcquired),
    }
}

one_of! {
    /// What `shoal acquire port` prints: the port reserved, or the one
    /// suggested in place of a taken one.
    pub enum PortAcquired {
        Reserved(shoal_protocol::model::PortReservation),
        Suggested(Suggested),
    }
}

one_of! {
    /// What `shoal acquire sim` prints: the simulator leased, or why none was.
    pub enum SimulatorAcquired {
        Leased(shoal_protocol::sim::Simulator),
        Refused(NotAcquired),
    }
}

one_of! {
    /// What `shoal acquire containers` prints: the containers started, or the
    /// port suggested in place of a taken one.
    pub enum ContainersAcquired {
        Started(shoal_protocol::containers::Containers),
        Suggested(Suggested),
    }
}

one_of! {
    /// What `shoal acquire resource` and `repo` print: the lease, or why none
    /// was granted.
    pub enum ResourceAcquired {
        Leased(shoal_protocol::resources::ResourceLease),
        Refused(NotAcquired),
    }
}

one_of! {
    /// What `shoal acquire secret` prints: the grant, or why none was given.
    pub enum SecretAcquired {
        Granted(shoal_protocol::secrets::SecretGrant),
        Refused(NotAcquired),
    }
}

one_of! {
    /// What `shoal leases` prints: one workspace's leases of one kind or every
    /// kind, or each workspace's.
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

outputs!(Leases, Releases, Suggested);
