//! The configuration completion reads: configured commands, agents, modes
//! and the other names config defines, from the typed workspace's layers
//! when the daemon names them.
use std::{collections::BTreeSet, ffi::OsStr};

use anyhow::Context as _;

use super::{
    candidates::{current_space, live, own_space},
    typed::Typed,
};
use crate::model::{Space, Spaces};
use crate::{
    agent::Agent,
    ai,
    cli::agents,
    client::connection::CommandPaths,
    config::{
        Config,
        modes::ModeName,
        repo::ConfigLayers,
        resolve::{Effective, Stack},
    },
    named_commands::Commands,
    protocol::ConfigTarget,
    workspace_context::{ScopeOrder, WorkspaceContext},
};
use shoal_protocol::repository::Selector;
use shoal_protocol::space_names::SpaceSelector;

/// The configuration completion reads, from the current directory when no
/// workspace resolves.
pub(super) struct Settings {
    pub(super) commands: Commands,
    /// The agents' launchers, whose programs decide which agents complete.
    pub(super) launchers: Commands,
    /// Agents pickers offer, installed or not.
    pub(super) agents: Vec<Agent>,
    pub(super) modes: Vec<ModeName>,
    /// The keys `config show` reports: every option, and each named entry
    /// a layer sets.
    pub(super) config_keys: Vec<String>,
    /// The names of what config defines that an argument names.
    pub(super) names: ConfiguredNames,
}

/// The names of what config defines that an argument names, none while
/// the layers do not resolve.
#[derive(Default)]
pub(super) struct ConfiguredNames {
    pub(super) git_profiles: Vec<String>,
    /// Only those a scoped caller acquires, after approval.
    pub(super) secrets: Vec<String>,
    pub(super) simulator_profiles: Vec<String>,
    pub(super) demos: Vec<String>,
    /// The global config's triggers and the target repository's.
    pub(super) triggers: Vec<String>,
}

impl Typed {
    pub(super) fn command_names(&self) -> Vec<String> {
        self.settings().commands.keys().cloned().collect()
    }

    /// Whether `agent`'s programs are on `search_path`, including the ones
    /// integrations add, such as Happy's.
    pub(super) fn launchable(&self, agent: &Agent, search_path: &OsStr) -> bool {
        agents::installed(agent, &self.settings().launchers, search_path)
    }

    pub(super) fn settings(&self) -> &Settings {
        self.settings.get_or_init(|| self.load_settings())
    }

    fn load_settings(&self) -> Settings {
        let Ok(paths) = self.paths() else {
            return Settings {
                commands: Commands::new(),
                launchers: ai::default_commands(),
                agents: crate::ai::PROVIDERS
                    .iter()
                    .filter_map(|provider| provider.name.parse().ok())
                    .collect(),
                modes: (crate::config::modes::built_in_modes().into_keys())
                    .map(ModeName::from)
                    .collect(),
                config_keys: config_keys(&Config::default(), &ConfigLayers::default()),
                names: ConfiguredNames::default(),
            };
        };
        // Modes and rules may be defined only by the files beside it.
        let global = Config::load_with_templates(&paths).unwrap_or_default();
        let (layers, trigger_layers) = self.read_layers(&paths).unwrap_or_default();
        let settings = layered_settings(&global, &layers);
        with_repository_triggers(settings, &global, trigger_layers.as_ref())
    }

    /// The layers of the config completion reads, and those of the
    /// repository whose triggers run, if any.
    fn read_layers(&self, paths: &CommandPaths) -> Option<(ConfigLayers, Option<ConfigLayers>)> {
        let runtime = (tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build())
        .ok()?;
        let read = runtime.block_on(live(async {
            let targets = self.config_target(paths).await?;
            let layers = crate::client::config::config_layers(paths, targets.config).await?;
            let triggers = match targets.triggers {
                Some(repository) => Some(trigger_layers(paths, repository).await?),
                None => None,
            };
            anyhow::Ok((layers, triggers))
        }));
        read.ok()
    }
}

/// The layers of the registered checkout of `repository`, whose triggers
/// the daemon runs, without those a contribution's tracked config defines.
async fn trigger_layers(
    paths: &CommandPaths,
    repository: Selector,
) -> anyhow::Result<ConfigLayers> {
    let repositories = crate::client::repositories::list(paths).await?;
    let repository = crate::repository::select(&repositories, repository).await?;
    let target = ConfigTarget::Repository(repository.id.clone().into());
    let layers = crate::client::config::config_layers(paths, target).await?;
    Ok(running_triggers(layers, repository.contribution))
}

/// `layers` without a contribution's tracked triggers, which never run.
pub(super) fn running_triggers(mut layers: ConfigLayers, contribution: bool) -> ConfigLayers {
    if contribution {
        layers.worktree_file.triggers.clear();
    }
    layers
}

/// Whose config completion reads, and the repository whose triggers run.
#[derive(Debug)]
pub(super) struct ConfigTargets {
    pub(super) config: ConfigTarget,
    /// None for a space without a repository, whose triggers are the
    /// global config's alone.
    pub(super) triggers: Option<Selector>,
}

impl Typed {
    /// Whose config completion reads: the repository `--repo` names, else
    /// that of the space the command acts on, else the registered
    /// checkout's the shell is in.
    async fn config_target(&self, paths: &CommandPaths) -> anyhow::Result<ConfigTargets> {
        if let Some(targets) = self.named_targets()? {
            return Ok(targets);
        }
        let spaces = crate::client::spaces::list(paths).await?;
        match self.config_space(&spaces) {
            Some(space) => Ok(space_targets(space, self.converting_to_chat)),
            None => self.checkout_targets(paths).await,
        }
    }

    /// The targets the line decides without the daemon: the repository
    /// `--repo` names, or the global config alone where an issue or PR
    /// names the space, which only the daemon's item lookup resolves.
    pub(super) fn named_targets(&self) -> anyhow::Result<Option<ConfigTargets>> {
        if let Some(repository) = self.repository_selector()? {
            return Ok(Some(ConfigTargets {
                config: ConfigTarget::Repository(repository.clone()),
                triggers: Some(repository),
            }));
        }
        Ok(self.item_target.then_some(ConfigTargets {
            config: ConfigTarget::Global,
            triggers: None,
        }))
    }

    /// The space the command acts on, as commands find it, else the
    /// current one while a typed space is incomplete or unknown. A scoped
    /// caller converts its own space, whatever directory it is in.
    fn config_space<'a>(&self, spaces: &'a Spaces) -> Option<&'a Space> {
        let workspaces = spaces.clone().into_workspaces();
        let context = WorkspaceContext::from_directory(&workspaces, self.directory.as_deref());
        let own_chat = crate::env::own_chat(&self.env);
        if self.converting && crate::env::inherited_scope(&self.env).is_some() {
            let scoping = self.workspace_scoping();
            let own = own_space(self.workspace.as_ref(), own_chat, scoping, &context)?;
            return (spaces.iter()).find(|space| own.selects(&space.id, space.number));
        }
        let here = context.resolve(None, self.workspace_scoping(), ScopeOrder::AfterDirectory);
        current_space(self.workspace.as_ref(), own_chat.clone(), spaces, here)
            .or_else(|| current_space(None, own_chat, spaces, here))
    }

    /// The targets of the registered checkout the shell is in, as
    /// commands that act in a repository read it outside a space.
    async fn checkout_targets(&self, paths: &CommandPaths) -> anyhow::Result<ConfigTargets> {
        let directory = self.directory.as_deref().context("no current directory")?;
        let root = crate::repository::worktree_root(directory).await?;
        let repositories = crate::client::repositories::list(paths).await?;
        let checkout = (repositories.iter())
            .find(|repository| Some(&repository.path) == root.as_ref())
            .context("no current space or checkout")?;
        let repository = Selector::from(checkout.id.clone());
        Ok(ConfigTargets {
            config: ConfigTarget::Repository(repository.clone()),
            triggers: Some(repository),
        })
    }

    /// The repository the command names, as it resolves it.
    pub(super) fn repository_selector(&self) -> anyhow::Result<Option<Selector>> {
        let Some(repository) = self.repository.clone() else {
            return Ok(None);
        };
        Ok(Some(crate::repository::named_in(
            repository,
            self.directory.as_deref(),
        )?))
    }
}

/// Whose config a command reads for `space`, as the daemon resolves it: a
/// workspace's own, with its worktree's file, unless the command converts
/// it to a chat, which runs under its repository's checkout, as every chat
/// does. Triggers run from the repository's checkout either way.
pub(super) fn space_targets(space: &Space, converting_to_chat: bool) -> ConfigTargets {
    let repository = space.repository_id().map(|id| Selector::from(id.clone()));
    let config = match (&repository, space.is_chat() || !converting_to_chat) {
        (Some(repository), false) => ConfigTarget::Repository(repository.clone()),
        _ => ConfigTarget::Space(SpaceSelector::id(&space.id)),
    };
    ConfigTargets {
        config,
        triggers: repository,
    }
}

pub(super) fn layered_settings(global: &Config, layers: &ConfigLayers) -> Settings {
    let config_keys = config_keys(global, layers);
    let commands: Commands = Stack::new(global, layers)
        .map(|stack| stack.named(|config| &config.commands))
        .unwrap_or_default()
        .into_iter()
        .map(|(name, (argv, _))| (name, argv))
        .collect();
    let resolved = global.resolve(layers);
    let names = (resolved.as_ref()).map_or_else(
        |_| ConfiguredNames::default(),
        |settings| configured_names(global, settings),
    );
    let launchers = match &resolved {
        Ok(settings) => settings.launchers.clone(),
        Err(_) => ai::default_commands(),
    };
    let modes = match &resolved {
        Ok(settings) => settings
            .modes
            .keys()
            .map(|name| name.as_str().into())
            .collect(),
        Err(_) => (crate::config::modes::built_in_modes().into_keys())
            .map(ModeName::from)
            .collect(),
    };
    // The target's agents, so a repository's own are agents here too.
    let agents = resolved.map_or_else(
        |_| {
            let tools = global.tools().unwrap_or_default();
            (crate::ai::agents(&tools))
                .filter_map(|name| name.parse().ok())
                .collect()
        },
        |settings| agents::names(&settings),
    );
    Settings {
        commands,
        launchers,
        agents,
        modes,
        config_keys,
        names,
    }
}

fn configured_names(global: &Config, settings: &Effective) -> ConfiguredNames {
    let secrets = (settings.secrets.iter()).filter(|(_, secret)| secret.requires_approval);
    let simulators = &global.machine.simulators;
    ConfiguredNames {
        git_profiles: global
            .machine
            .git_profiles
            .names()
            .map(str::to_owned)
            .collect(),
        secrets: secrets.map(|(name, _)| name.clone()).collect(),
        simulator_profiles: simulators.profiles.keys().cloned().collect(),
        demos: settings.demos.keys().cloned().collect(),
        triggers: trigger_names(global, Some(settings)),
    }
}

/// `settings` with the triggers the daemon runs: the global config's and
/// those of the repository whose registered checkout `repository` layers,
/// in place of a worktree's.
pub(super) fn with_repository_triggers(
    mut settings: Settings,
    global: &Config,
    repository: Option<&ConfigLayers>,
) -> Settings {
    let resolved = repository.and_then(|layers| global.resolve(layers).ok());
    settings.names.triggers = trigger_names(global, resolved.as_ref());
    settings
}

/// The global config's triggers and those `repository` resolves.
fn trigger_names(global: &Config, repository: Option<&Effective>) -> Vec<String> {
    let repository = repository
        .into_iter()
        .flat_map(|settings| settings.triggers.keys().cloned());
    (global.triggers().into_keys())
        .chain(repository)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The keys of the options `layers` resolve over `global`, none while they
/// do not resolve.
fn config_keys(global: &Config, layers: &ConfigLayers) -> Vec<String> {
    let report = Stack::new(global, layers).and_then(|stack| stack.report());
    let entries = report.unwrap_or_default().into_iter();
    entries.map(|entry| entry.key).collect()
}
