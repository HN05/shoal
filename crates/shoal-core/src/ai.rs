use std::path::PathBuf;

mod builtin;
mod launch;
mod profiles;
mod resolve;
pub(crate) mod validate;

pub use builtin::PROVIDERS;
pub use builtin::default_commands;
pub(crate) use launch::Arguments;
pub use launch::{Environment, ReviewFields, Schema, oneshot_command};
pub use profiles::Agents;
pub(crate) use profiles::{Agent, profile_fields};
pub use resolve::{DEFAULT_PROMPT_CACHE, Tool, tools};
pub(crate) use resolve::{LaunchProfile, Tools};
pub use shoal_protocol::integrations::IntegrationKind;
pub(crate) use validate::validate;

shoal_states::states! {
    /// How Shoal runs a tool's agents: in a terminal, or detached with the
    /// execution wrapper as their Agent Client Protocol client.
    Transport {
        Terminal => "terminal",
        Acp => "acp",
    }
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

/// A tool's user instruction file, which Shoal creates only once one of
/// `homes` exists, or always where `homes` is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionsFile {
    pub path: PathBuf,
    pub homes: Vec<PathBuf>,
}

#[cfg(test)]
mod tests;
