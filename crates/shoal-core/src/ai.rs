use std::{collections::BTreeMap, path::PathBuf};

mod builtin;
mod launch;
mod resolve;
pub(crate) mod validate;

pub use builtin::PROVIDERS;
pub use builtin::default_commands;
pub(crate) use launch::Arguments;
pub use launch::{Environment, ReviewFields, Schema, oneshot_command};
pub use resolve::{DEFAULT_PROMPT_CACHE, Tool, tools};
pub(crate) use resolve::{LaunchProfile, Tools, inherit_launchers};
pub use shoal_protocol::integrations::IntegrationKind;
pub(crate) use validate::validate;

pub(crate) type Agents = BTreeMap<String, Agent>;

shoal_states::states! {
    /// How Shoal runs a tool's agents: in a terminal, or detached with the
    /// execution wrapper as their Agent Client Protocol client.
    Transport {
        Terminal => "terminal",
        Acp => "acp",
    }
}

#[derive(Debug, Default)]
pub struct Agent {
    pub(crate) skill_dir: Option<PathBuf>,
    pub(crate) command: Option<Vec<String>>,
    pub(crate) instructions: Option<Vec<String>>,
    pub(crate) resume: Option<Vec<String>>,
    pub(crate) resume_latest: Option<Vec<String>>,
    pub(crate) fork: Option<Vec<String>>,
    pub(crate) add_dir: Option<Vec<String>>,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) model_args: Option<Vec<String>>,
    pub(crate) effort_args: Option<Vec<String>>,
    pub(crate) gate: Option<Vec<String>>,
    pub(crate) gate_resume: Option<Vec<String>>,
    pub(crate) base: Option<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) env_remove: Vec<String>,
    pub(crate) retry: Option<bool>,
    pub(crate) prompt_cache_minutes: Option<u64>,
    pub(crate) proxy: Option<crate::proxy::Choice>,
    pub(crate) transport: Option<Transport>,
}

pub fn efforts(tool: Option<&str>) -> Vec<&'static str> {
    let named = PROVIDERS
        .iter()
        .find(|provider| Some(provider.name) == tool);
    let providers = named.map_or(PROVIDERS, std::slice::from_ref);
    let mut efforts = Vec::new();
    for effort in providers.iter().flat_map(|provider| provider.efforts) {
        if !efforts.contains(effort) {
            efforts.push(*effort);
        }
    }
    efforts
}

pub fn agents(tools: &Tools) -> impl Iterator<Item = &str> {
    tools
        .values()
        .filter(|tool| tool.runs_as_agent)
        .map(|tool| tool.name.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDirectory {
    pub path: PathBuf,
    pub homes: Vec<PathBuf>,
}

#[cfg(test)]
mod tests;
