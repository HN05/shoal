use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{options::Entry, repo::ConfigLayer};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentAbilities {
    pub forks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupt_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "named", rename_all = "snake_case")]
pub enum NamedCommand {
    Command { argv: Vec<String> },
    Agent,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct CommandDefinition {
    pub name: String,
    pub argv: Vec<String>,
    pub layer: ConfigLayer,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ConfigReport {
    pub entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReloadReport {
    pub diagnostics: Vec<String>,
}
