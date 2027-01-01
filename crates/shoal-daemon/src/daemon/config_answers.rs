use anyhow::Result;
use shoal_core::{
    agents,
    config::{Config, Effective, repo::ConfigLayers},
};
use shoal_protocol::{
    agent::Agent,
    config::answers::{AgentAbilities, CommandDefinition, ConfigReport, NamedCommand},
};

pub(super) fn agent_abilities(settings: &Effective, agent: &Agent) -> AgentAbilities {
    AgentAbilities {
        forks: agents::ensure_forks(settings, agent).is_ok(),
        interrupt_key: agents::agent_integration(settings, agent)
            .interrupt_key()
            .map(str::to_owned),
    }
}

pub(super) fn named_command(settings: &Effective, name: &str) -> NamedCommand {
    if let Some(entry) = settings.commands.get(name) {
        let argv = entry.argv.clone();
        return NamedCommand::Command { argv };
    }
    match agents::names(settings)
        .iter()
        .any(|agent| agent.name() == name)
    {
        true => NamedCommand::Agent,
        false => NamedCommand::Unknown,
    }
}

pub(super) fn command_definitions(
    global: &Config,
    layers: &ConfigLayers,
) -> Result<Vec<CommandDefinition>> {
    let stack = global.stack(layers)?;
    let definitions = stack.named(|config| &config.commands).into_iter();
    Ok(definitions
        .map(|(name, (entry, layer))| CommandDefinition {
            name,
            argv: entry.argv,
            layer,
        })
        .collect())
}

pub(super) fn config_report(global: &Config, layers: &ConfigLayers) -> Result<ConfigReport> {
    let stack = global.stack(layers)?;
    let mut warnings = stack.warnings().to_vec();
    warnings.extend(
        (layers.rejected_worktree_file.iter())
            .map(|error| format!("the worktree's config file is ignored: {error}")),
    );
    Ok(ConfigReport {
        entries: stack.report()?,
        warnings,
    })
}

#[cfg(test)]
mod tests;
