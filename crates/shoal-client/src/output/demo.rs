use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::space_names::SpaceName;

use std::collections::BTreeMap;

use crate::output::{acquisition::NotAcquired, one_of};
use shoal_protocol::demos::{Demo, Running};

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Listing {
    pub workspace: Option<SpaceName>,
    pub configured: BTreeMap<String, Demo>,
    pub running: Vec<Running>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Stopping {
    pub stopping: bool,
    /// The demo, or none for every demo of the workspace.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Screen {
    pub name: String,
    pub screen: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    pub sent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forwarding {
    pub name: String,
    pub machine: String,
    pub location: String,
    pub port: u16,
}

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum DemoStart {
        Started(Running),
        Refused(NotAcquired),
    }
}
