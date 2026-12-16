//! The daemon's answers to [`ConfigMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};

use super::super::{
    Manager,
    answer::Answer,
    config_answers,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, ConfigMethod, ConfigTarget, RepositoryLayers};
use shoal_core::config::{Config, Effective, repo::ConfigLayers};
use shoal_protocol::space_names::SpaceSelector;

mod labels;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ConfigMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        ConfigMethod::EditLabels {
            target,
            change,
            space,
            directory,
        } => {
            let context = super::label_context::resolve(
                manager,
                caller,
                space.as_ref(),
                directory.as_deref(),
            )
            .await?;
            Body::EntityLabels(
                labels::edit(manager, caller, context.as_ref(), target, change).await?,
            )
        }
        ConfigMethod::TrackedConfig { space } => Body::TrackedConfig(
            manager
                .repositories
                .space_tracked_config(&**manager, &space)
                .await?,
        ),
        ConfigMethod::LayeredConfig { target } => Body::LayeredConfig(RepositoryLayers::of(
            &manager
                .repositories
                .config_layers_for(&**manager, target)
                .await?,
        )?),
        ConfigMethod::ConfigValue { space, key } => {
            Body::ConfigValue(manager.config_value(&space, key, caller).await?)
        }
        ConfigMethod::AgentAbilities { space, agent } => {
            let settings = settings(manager, ConfigTarget::Space(space)).await?;
            Body::AgentAbilities(config_answers::agent_abilities(&settings, &agent))
        }
        ConfigMethod::NamedCommand { target, name } => {
            // The wrapper that runs the command reads the global file as it
            // is now, not the daemon's snapshot.
            let (global, layers) = global_and_layers(manager, target).await?;
            let settings = global.resolve(&layers)?;
            Body::NamedCommand(config_answers::named_command(&settings, &name))
        }
        ConfigMethod::Commands { target } => {
            let (global, layers) = global_and_layers(manager, target).await?;
            Body::CommandDefinitions(config_answers::command_definitions(&global, &layers)?)
        }
        ConfigMethod::Report { target } => {
            let (global, layers) = global_and_layers(manager, target).await?;
            Body::ConfigReport(config_answers::config_report(&global, &layers)?)
        }
        ConfigMethod::ConfigFiles { target } => Body::ConfigFiles(
            manager
                .repositories
                .config_files_for(&**manager, target)
                .await?,
        ),
        ConfigMethod::Demos { space } => {
            let settings = settings(manager, ConfigTarget::Space(space)).await?;
            Body::ConfiguredDemos(settings.into_settings().demos)
        }
        ConfigMethod::InstalledAgents {
            target,
            search_path,
        } => {
            let settings = settings(manager, target).await?;
            let search_path = std::ffi::OsStr::new(&search_path);
            Body::InstalledAgents(shoal_core::agents::installed_agents(&settings, search_path))
        }
    }))
}

/// The settings of `target` over the daemon's global config, with the mode
/// and rule files beside it.
async fn settings(manager: &Arc<Manager>, target: ConfigTarget) -> Result<Effective> {
    let repositories = &manager.repositories;
    repositories
        .target_settings_with_templates(&**manager, target)
        .await
}

/// The global config file as it is on disk now, with its templates, and
/// the repository layers of `target`, which a listing shows by layer.
async fn global_and_layers(
    manager: &Arc<Manager>,
    target: ConfigTarget,
) -> Result<(Config, ConfigLayers)> {
    let repositories = &manager.repositories;
    let global = Config::load_with_templates(&manager.paths)?;
    let layers = repositories
        .config_layers_from(&**manager, target, &global)
        .await?;
    Ok((global, layers))
}

impl Checked for ConfigMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::TrackedConfig { .. }
            | Self::ConfigValue { .. }
            | Self::AgentAbilities { .. }
            | Self::Demos { .. }
            | Self::InstalledAgents { .. } => Some(TargetCheck::Space),
            Self::EditLabels { .. }
            | Self::LayeredConfig { .. }
            | Self::NamedCommand { .. }
            | Self::Commands { .. }
            | Self::Report { .. }
            | Self::ConfigFiles { .. } => None,
        }
    }
}

impl Scoped for ConfigMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ConfigMethod::EditLabels { .. } => {
                labels::authorize(manager, caller, self).await?;
                None
            }
            ConfigMethod::LayeredConfig { target }
            | ConfigMethod::NamedCommand { target, .. }
            | ConfigMethod::Commands { target }
            | ConfigMethod::Report { target }
            | ConfigMethod::ConfigFiles { target }
            | ConfigMethod::InstalledAgents { target, .. } => {
                scope_target(target, manager, caller).await?
            }
            ConfigMethod::TrackedConfig { space }
            | ConfigMethod::ConfigValue { space, .. }
            | ConfigMethod::AgentAbilities { space, .. }
            | ConfigMethod::Demos { space } => Some(space),
        })
    }

    fn need(&self) -> Need {
        match self {
            ConfigMethod::Demos { .. } => Need::Read(Reading::Only),
            ConfigMethod::TrackedConfig { .. }
            | ConfigMethod::LayeredConfig { .. }
            | ConfigMethod::AgentAbilities { .. }
            | ConfigMethod::NamedCommand { .. }
            | ConfigMethod::Commands { .. }
            | ConfigMethod::Report { .. }
            | ConfigMethod::ConfigFiles { .. }
            | ConfigMethod::InstalledAgents { .. } => Need::ReadControlled(Reading::Only),
            ConfigMethod::EditLabels { .. } | ConfigMethod::ConfigValue { .. } => Need::Control,
        }
    }
}

/// The space `target` names, which the caller's scope must reach. The
/// settings of its own repository choose what it opens there, so it reads
/// only those of a repository.
async fn scope_target<'a>(
    target: &'a mut ConfigTarget,
    manager: &Manager,
    caller: &Caller,
) -> Result<Option<&'a mut SpaceSelector>> {
    Ok(match target {
        ConfigTarget::Repository(repository) => {
            *repository = manager
                .coordination
                .own_repository(
                    manager,
                    caller,
                    repository,
                    "scoped processes read only their own repository's config",
                )
                .await?;
            None
        }
        ConfigTarget::Global => None,
        ConfigTarget::Space(space) => Some(space),
    })
}

#[cfg(test)]
mod tests;
