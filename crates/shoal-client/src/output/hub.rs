use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::{
    devices::ClientDevices,
    hub::{Overview, pairing::Pairing},
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Paired {
    #[serde(flatten)]
    pub pairing: Pairing,
    pub join: String,
    pub installer: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

crate::one_of! {
    /// What `shoal network ls` prints: the machines, or with `--devices`
    /// the clients, each with its devices.
    #[derive(Debug)]
    pub enum NetworkListing {
        Machines(Box<Overview>),
        Clients(Vec<ClientDevices>),
    }
}
