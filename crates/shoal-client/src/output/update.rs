//! What `shoal update` prints.
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::HubUpdate;

/// Where `shoal update` installed a release, or found it installed.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Update {
    /// This machine, which is the hub or in no hub.
    ThisMachine(Executable),
    /// The hub this machine joined.
    Hub(HubUpdate),
}

/// The executable `shoal update` replaced, or found current.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Executable {
    pub updated: bool,
    /// The version it replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub version: String,
    /// The latest release, when it was not newer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    pub path: PathBuf,
    /// The hub's release, when the hub refuses this machine for running
    /// another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_release: Option<String>,
}
