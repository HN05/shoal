use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::HubUpdate;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Update {
    ThisMachine(Executable),
    Hub(HubUpdate),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Executable {
    pub updated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    pub path: PathBuf,
    /// The hub's release, when the hub refuses this machine for running
    /// another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_release: Option<String>,
}
