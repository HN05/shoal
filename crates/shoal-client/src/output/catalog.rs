//! What `shoal catalog` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::one_of;
use shoal_protocol::{
    containers::ContainerCatalog, model::PortCatalog, resources::Catalog as ResourceCatalog,
    secrets::SecretCatalog, sim::SimulatorCatalog,
};

/// Every kind's catalog for one workspace.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Catalog {
    pub ports: PortCatalog,
    pub simulators: SimulatorCatalog,
    pub containers: ContainerCatalog,
    pub resources: ResourceCatalog,
    pub secrets: SecretCatalog,
}

one_of! {
    /// What `shoal catalog` prints: every kind's catalog, or one kind's.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Catalogs {
        All(Catalog),
        Ports(PortCatalog),
        Simulators(SimulatorCatalog),
        Containers(ContainerCatalog),
        Resources(ResourceCatalog),
        Secrets(SecretCatalog),
    }
}
