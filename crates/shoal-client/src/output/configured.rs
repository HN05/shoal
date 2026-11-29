//! What `shoal run` lists of the configured commands.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::config::repo::ConfigLayer;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct CommandDefinition {
    pub name: String,
    pub argv: Vec<String>,
    pub layer: ConfigLayer,
}
