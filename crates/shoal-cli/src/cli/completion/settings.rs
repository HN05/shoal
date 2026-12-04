//! The configuration completion reads: configured commands, agents, modes
//! and the other names config defines, from the typed workspace's layers
//! when the daemon names them.
use std::{collections::BTreeSet, ffi::OsStr};

use anyhow::Context as _;

use super::{candidates::live, typed::Typed};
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
    scoping::Scoping,
    workspace_context::{ScopeOrder, WorkspaceContext},
};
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
        match trigger_layers {
            Some(repository) => with_repository_triggers(settings, &global, &repository),
            None => settings,
        }
    }

    /// The layers of the config completion reads, and, where they are a
    /// workspace's, its repository's, whose triggers run.
    fn read_layers(&self, paths: &CommandPaths) -> Option<(ConfigLayers, Option<ConfigLayers>)> {
        let runtime = (tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build())
        .ok()?;
        let read = runtime.block_on(live(async {
            let targets = self.config_target(paths).await?;
            let layers = crate::client::config::config_layers(paths, targets.config).await?;
            let triggers = match targets.triggers {
                Some(target) => Some(crate::client::config::config_layers(paths, target).await?),
                None => None,
            };
            anyhow::Ok((layers, triggers))
        }));
        read.ok()
    }
}

/// Whose config completion reads, and whose triggers.
struct ConfigTargets {
    config: ConfigTarget,
    /// The repository whose registered checkout's triggers run, where it
    /// is not `config`, as for a workspace, whose worktree may change them.
    triggers: Option<ConfigTarget>,
}

impl Typed {
    /// Whose config completion reads: the repository `--repo` names, else
    /// the typed chat's or the typed or current workspace's, else the
    /// registered checkout's the shell is in.
    async fn config_target(&self, paths: &CommandPaths) -> anyhow::Result<ConfigTargets> {
        if let Some(repository) = self.repository_target()? {
            return Ok(ConfigTargets {
                config: repository,
                triggers: None,
            });
        }
        let spaces = crate::client::spaces::list(paths).await?;
        // The daemon reads a chat's config from its repository's checkout,
        // whose triggers it runs too.
        if let Some(chat) = typed_chat(self.workspace.as_ref(), &spaces) {
            return Ok(ConfigTargets {
                config: ConfigTarget::Space(SpaceSelector::id(&chat.id)),
                triggers: None,
            });
        }
        let workspaces = spaces.into_workspaces();
        let context = WorkspaceContext::from_directory(&workspaces, self.directory.as_deref());
        let workspace = context
            .resolve(
                self.workspace.as_ref(),
                self.workspace_scoping(),
                ScopeOrder::AfterDirectory,
            )
            // Command names remain available from cwd while a typed
            // workspace is incomplete or unknown.
            .or_else(|| context.resolve(None, Scoping::Unscoped, ScopeOrder::AfterDirectory));
        Ok(match workspace {
            Some(workspace) => ConfigTargets {
                config: ConfigTarget::Space(SpaceSelector::id(&workspace.id)),
                triggers: Some(ConfigTarget::Repository(
                    workspace.repository_id().clone().into(),
                )),
            },
            None => ConfigTargets {
                config: self.checkout_target(paths).await?,
                triggers: None,
            },
        })
    }

    /// The registered repository whose checkout the shell is in, as
    /// commands that act in a repository read it outside a workspace.
    async fn checkout_target(&self, paths: &CommandPaths) -> anyhow::Result<ConfigTarget> {
        let directory = self.directory.as_deref().context("no current directory")?;
        let root = crate::repository::worktree_root(directory).await?;
        let repositories = crate::client::repositories::list(paths).await?;
        let checkout = (repositories.iter())
            .find(|repository| Some(&repository.path) == root.as_ref())
            .context("no current workspace or checkout")?;
        Ok(ConfigTarget::Repository(checkout.id.clone().into()))
    }

    /// The repository `--repo` names, as the command resolves it.
    pub(super) fn repository_target(&self) -> anyhow::Result<Option<ConfigTarget>> {
        let Some(repository) = self.repository.clone() else {
            return Ok(None);
        };
        let selector = crate::repository::named_in(repository, self.directory.as_deref())?;
        Ok(Some(ConfigTarget::Repository(selector)))
    }
}

/// The chat among `spaces` that `typed` selects, whose config is not a
/// workspace's.
pub(super) fn typed_chat<'a>(
    typed: Option<&SpaceSelector>,
    spaces: &'a Spaces,
) -> Option<&'a Space> {
    let typed = typed?;
    (spaces.iter()).find(|space| space.is_chat() && typed.selects(&space.id, space.number))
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

/// `settings` with the triggers of the repository whose registered
/// checkout's config `repository` layers, which the daemon runs, in place
/// of a worktree's.
pub(super) fn with_repository_triggers(
    mut settings: Settings,
    global: &Config,
    repository: &ConfigLayers,
) -> Settings {
    let resolved = global.resolve(repository).ok();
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
