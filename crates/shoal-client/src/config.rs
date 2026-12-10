//! What the daemon answers of the config of a space or a repository: its
//! layers, which the caller resolves itself, the values it cannot read
//! itself, and what the resolved settings decide.
use std::collections::BTreeMap;

use anyhow::Result;
use serde::de::DeserializeOwned;

use crate::connection::{Daemon, Prepared, request};
use shoal_protocol::{
    agent::Agent,
    config::{
        answers::{AgentAbilities, CommandDefinition, ConfigReport, NamedCommand},
        check::ConfigFiles,
        value::{Resolved, ValueKey},
    },
    demos::Demo,
    protocol::{ConfigMethod, ConfigTarget, RepositoryLayers},
    space_names::SpaceSelector,
};

/// The repository configuration layers that apply to `target`, below the
/// global configuration, read as `L`.
pub async fn config_layers<L: DeserializeOwned>(
    daemon: &impl Daemon,
    target: ConfigTarget,
) -> Result<L> {
    let layers = layered_config(target).send(daemon).await?;
    layers.read()
}

/// What [`config_layers`] asks for `target`, as the picker that chooses the
/// space whose layers it reads judges it.
pub fn layered_config(target: ConfigTarget) -> Prepared<RepositoryLayers> {
    Prepared::new(ConfigMethod::LayeredConfig { target })
}

/// The value of `key` for `space`, which the caller cannot read itself.
pub async fn config_value(
    daemon: &impl Daemon,
    space: SpaceSelector,
    key: ValueKey,
) -> Result<String> {
    let Resolved(value) = request(daemon, ConfigMethod::ConfigValue { space, key }).await?;
    Ok(value)
}

/// What Shoal can do with the sessions of `agent` under `space`'s settings.
pub async fn agent_abilities(
    daemon: &impl Daemon,
    space: SpaceSelector,
    agent: Agent,
) -> Result<AgentAbilities> {
    request(daemon, ConfigMethod::AgentAbilities { space, agent }).await
}

/// What `name` runs under `target`'s settings.
pub async fn named_command(
    daemon: &impl Daemon,
    target: ConfigTarget,
    name: String,
) -> Result<NamedCommand> {
    request(daemon, ConfigMethod::NamedCommand { target, name }).await
}

/// The commands `target`'s settings configure, each with its layer.
pub async fn commands(
    daemon: &impl Daemon,
    target: ConfigTarget,
) -> Result<Vec<CommandDefinition>> {
    request(daemon, ConfigMethod::Commands { target }).await
}

/// Every setting of `target` with its layer.
pub async fn report(daemon: &impl Daemon, target: ConfigTarget) -> Result<ConfigReport> {
    request(daemon, ConfigMethod::Report { target }).await
}

/// Where `target`'s repository layers live, which the caller checks itself.
pub async fn files(daemon: &impl Daemon, target: ConfigTarget) -> Result<ConfigFiles> {
    request(daemon, ConfigMethod::ConfigFiles { target }).await
}

/// The demos `space`'s settings configure, by name.
pub async fn demos(daemon: &impl Daemon, space: SpaceSelector) -> Result<BTreeMap<String, Demo>> {
    request(daemon, ConfigMethod::Demos { space }).await
}

/// The agents `space`'s settings know whose programs `search_path` holds.
pub async fn installed_agents(
    daemon: &impl Daemon,
    space: SpaceSelector,
    search_path: &std::ffi::OsStr,
) -> Result<Vec<Agent>> {
    let search_path = search_path.to_string_lossy().into_owned();
    request(daemon, ConfigMethod::InstalledAgents { space, search_path }).await
}
