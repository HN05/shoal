//! What the daemon answers of a target's resolved settings, which the CLI
//! shows or acts on without resolving the config itself.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{options::Entry, repo::ConfigLayer};

/// What Shoal can do with the sessions of an agent under a space's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentAbilities {
    /// Whether a new session of the agent starts from a fork of another.
    pub forks: bool,
    /// The key that cancels the agent's running turn, unless Shoal knows
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupt_key: Option<String>,
}

/// What a name runs under a target's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "named", rename_all = "snake_case")]
pub enum NamedCommand {
    /// The configured command, before its placeholders are expanded.
    Command {
        argv: Vec<String>,
    },
    /// No command, but an agent of that name.
    Agent,
    Unknown,
}

/// A configured command, with the layer that defines it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct CommandDefinition {
    pub name: String,
    pub argv: Vec<String>,
    pub layer: ConfigLayer,
}

/// Every setting of a target with the layer it comes from, and what
/// reading the layers warned of.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ConfigReport {
    pub entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}
