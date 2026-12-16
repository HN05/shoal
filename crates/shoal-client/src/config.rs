use std::collections::BTreeMap;

use anyhow::Result;
use serde::de::DeserializeOwned;

use crate::connection::{Daemon, Prepared, not_running, request};
use shoal_protocol::{
    agent::Agent,
    config::{
        answers::{AgentAbilities, CommandDefinition, ConfigReport, NamedCommand, ReloadReport},
        check::ConfigFiles,
        value::{Resolved, ValueKey},
    },
    demos::Demo,
    protocol::{ConfigMethod, ConfigTarget, DaemonMethod, RepositoryLayers},
    space_names::SpaceSelector,
};

pub async fn edit_labels(
    daemon: &impl Daemon,
    target: shoal_protocol::labels::EditTarget,
    change: shoal_protocol::labels::Change,
    space: Option<SpaceSelector>,
    directory: Option<std::path::PathBuf>,
) -> Result<shoal_protocol::labels::Report> {
    request(
        daemon,
        ConfigMethod::EditLabels {
            target,
            change,
            space,
            directory,
        },
    )
    .await
}

pub async fn config_layers<L: DeserializeOwned>(
    daemon: &impl Daemon,
    target: ConfigTarget,
) -> Result<L> {
    let layers = layered_config(target).send(daemon).await?;
    layers.read()
}

pub fn layered_config(target: ConfigTarget) -> Prepared<RepositoryLayers> {
    Prepared::new(ConfigMethod::LayeredConfig { target })
}

pub async fn config_value(
    daemon: &impl Daemon,
    space: SpaceSelector,
    key: ValueKey,
) -> Result<String> {
    let Resolved(value) = request(daemon, ConfigMethod::ConfigValue { space, key }).await?;
    Ok(value)
}

pub async fn agent_abilities(
    daemon: &impl Daemon,
    space: SpaceSelector,
    agent: Agent,
) -> Result<AgentAbilities> {
    request(daemon, ConfigMethod::AgentAbilities { space, agent }).await
}

pub async fn named_command(
    daemon: &impl Daemon,
    target: ConfigTarget,
    name: String,
) -> Result<NamedCommand> {
    request(daemon, ConfigMethod::NamedCommand { target, name }).await
}

pub async fn commands(
    daemon: &impl Daemon,
    target: ConfigTarget,
) -> Result<Vec<CommandDefinition>> {
    request(daemon, ConfigMethod::Commands { target }).await
}

pub async fn report(daemon: &impl Daemon, target: ConfigTarget) -> Result<ConfigReport> {
    request(daemon, ConfigMethod::Report { target }).await
}

/// Where `target`'s repository layers live, which the caller checks itself.
pub async fn files(daemon: &impl Daemon, target: ConfigTarget) -> Result<ConfigFiles> {
    request(daemon, ConfigMethod::ConfigFiles { target }).await
}

pub async fn demos(daemon: &impl Daemon, space: SpaceSelector) -> Result<BTreeMap<String, Demo>> {
    request(daemon, ConfigMethod::Demos { space }).await
}

pub async fn installed_agents(
    daemon: &impl Daemon,
    target: ConfigTarget,
    search_path: &std::ffi::OsStr,
) -> Result<Vec<Agent>> {
    let search_path = search_path.to_string_lossy().into_owned();
    let method = ConfigMethod::InstalledAgents {
        target,
        search_path,
    };
    request(daemon, method).await
}

/// None means no daemon is running; startup will read the files.
pub async fn reload(daemon: &impl Daemon) -> Result<Option<ReloadReport>> {
    match request(daemon, DaemonMethod::ReloadConfig).await {
        Ok(report) => Ok(Some(report)),
        Err(error) if not_running(&error) => Ok(None),
        Err(error) => Err(error),
    }
}
