//! One declaration of each repository-overridable option drives both
//! layering and provenance, so a reported layer is the one whose value is in
//! effect.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::agent::Agent;
use crate::config::{
    Config, modes,
    options::{self, Entry, Merge, Options},
    repo::{ConfigLayer as Layer, ConfigLayers, RepoConfig, Settings},
    same_as,
};
use shoal_protocol::labels::{Source, Sources};

#[derive(Debug, Serialize)]
pub struct Effective {
    #[serde(skip)]
    pub diagnostics: Vec<crate::config::recovery::Diagnostic>,
    #[serde(flatten)]
    settings: Box<Settings>,
    #[serde(skip)]
    pub tools: crate::ai::Tools,
    /// Each agent's launcher, or the nearest of its bases'.
    #[serde(skip)]
    pub launchers: crate::named_commands::Commands,
    #[serde(skip)]
    pub resume_commands: crate::named_commands::Commands,
    #[serde(skip)]
    pub(crate) proxies: BTreeMap<String, crate::proxy::Proxy>,
    /// The secrets agents receive: every one but those a webhook trigger
    /// of the repository or the global config signs requests with.
    #[serde(skip)]
    pub agent_secrets: crate::secrets::Secrets,
}

impl std::ops::Deref for Effective {
    type Target = Settings;

    fn deref(&self) -> &Settings {
        &self.settings
    }
}

impl std::ops::DerefMut for Effective {
    fn deref_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }
}

#[derive(Debug, Clone, Default)]
pub struct GlobalLayer {
    pub config: RepoConfig,
    pub(crate) files: modes::Files,
}

impl GlobalLayer {
    pub(crate) fn fill(&mut self, directory: &std::path::Path) -> Result<()> {
        self.files = modes::fill(&mut self.config, &[directory.to_owned()])?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Stack {
    layers: [(RepoConfig, Layer); 6],
    template_files: [(modes::Files, Layer); 4],
    warnings: Vec<String>,
}

impl Stack {
    pub(crate) fn with_diagnostics(
        mut self,
        diagnostics: &[crate::config::recovery::Diagnostic],
    ) -> Self {
        self.warnings
            .extend(diagnostics.iter().map(|diagnostic| diagnostic.message()));
        self
    }

    pub fn new(global: &Config, repository: &ConfigLayers) -> Result<Self> {
        Self::over(global.global_layers(), repository)
    }

    /// The stack of `global`, the shared config's layer and this machine's
    /// own, under `repository`'s layers, with each key a `same_as`
    /// reference names holding its target's value; fails for a reference
    /// that cannot be followed.
    pub(crate) fn over(global: [GlobalLayer; 2], repository: &ConfigLayers) -> Result<Self> {
        let [shared, global] = global;
        let mut configs = [
            RepoConfig::built_in(),
            shared.config,
            global.config,
            repository.worktree_file.clone(),
            repository.shared_repository.clone(),
            repository.local_config.clone(),
        ];
        follow_references(&mut configs)?;
        let [built_in, layers @ ..] = &mut configs;
        crate::config_error::at(
            &["agents"],
            built_in
                .agents
                .add_launchers(layers.iter().map(|layer| &layer.agents)),
        )?;
        let [
            built_in,
            shared_config,
            global_config,
            worktree_file,
            shared_repository,
            local_config,
        ] = configs;
        let layers = [
            (built_in, Layer::BuiltInDefault),
            (shared_config, Layer::SharedConfig),
            (global_config, Layer::GlobalConfig),
            (worktree_file, Layer::WorktreeFile),
            (shared_repository, Layer::SharedRepository),
            (local_config, Layer::LocalConfig),
        ];
        let warnings = layers
            .iter()
            .flat_map(|(config, layer)| {
                (config.normalize().into_iter()).map(move |warning| format!("{layer}: {warning}"))
            })
            .collect();
        let template_files = [
            (shared.files, Layer::SharedConfig),
            (global.files, Layer::GlobalConfig),
            (
                repository.worktree_template_files.clone(),
                Layer::WorktreeFile,
            ),
            (repository.local_template_files.clone(), Layer::LocalConfig),
        ];
        Ok(Self {
            layers,
            template_files,
            warnings,
        })
    }

    /// The settings in effect; fails when the layers combine into an invalid
    /// setting, such as a repository `ports.start` above the global `ports.end`.
    pub(crate) fn resolve(self) -> Result<Settings> {
        let configs = self.layers.map(|(config, _)| config);
        let (mut base, repository) = levels(&configs);
        base.validate_resources().context("layered global config")?;
        // Each layer is valid alone; the repository's layered names must agree
        // too. A repository name that shadows a global one is allocation's
        // concern, so a conflict there never blocks the workspace's settings.
        repository
            .validate_resources()
            .context("layered repository config")?;
        base.merge(repository, Merge::RepositoryOverGlobal);
        let settings = base.resolve("")?;
        crate::config_error::at(&["ports"], settings.ports.validate())?;
        Ok(settings)
    }

    pub fn repository_labels(&self) -> Sources {
        let mut labels = Sources::default();
        for (config, layer) in self.sources() {
            labels.extend(&config.labels, Source::Config(layer));
        }
        labels
    }

    pub fn label_layer(&self, target: &shoal_protocol::labels::EditTarget) -> Option<Layer> {
        use shoal_protocol::labels::EditTarget;
        if let EditTarget::Resource(name) = target {
            self.resource_labels().get(name)?;
        }
        self.sources().into_iter().find_map(|(config, layer)| {
            let present = match target {
                EditTarget::Profile(name) => config.agents.profiles.contains_key(name),
                EditTarget::Resource(name) => match name.split_once('.') {
                    Some((pool, member)) => config
                        .resource_pools
                        .get(pool)
                        .is_some_and(|pool| pool.resources.contains_key(member)),
                    None => config.resources.contains_key(name),
                },
                _ => false,
            };
            present.then_some(layer)
        })
    }

    pub fn profile_labels(&self) -> BTreeMap<String, Sources> {
        let mut profiles = BTreeMap::<String, Sources>::new();
        for (config, layer) in self.sources() {
            for (name, profile) in &config.agents.profiles {
                profiles
                    .entry(name.clone())
                    .or_default()
                    .extend(&profile.labels, Source::Config(layer));
            }
        }
        profiles
    }

    pub fn resource_labels(&self) -> BTreeMap<String, Sources> {
        let mut resources = BTreeMap::<String, Sources>::new();
        let mut pools = BTreeMap::new();
        for (config, _) in &self.layers {
            crate::resources::merge(&mut pools, config.resource_pools.clone());
        }
        for (config, layer) in self.sources() {
            for (name, resource) in &config.resources {
                resources
                    .entry(name.clone())
                    .or_default()
                    .extend(resource.labels(), Source::Config(layer));
            }
            for (pool, config) in &config.resource_pools {
                for (name, resource) in &config.resources {
                    if !pools[pool].resources.contains_key(name) {
                        continue;
                    }
                    resources
                        .entry(format!("{pool}.{name}"))
                        .or_default()
                        .extend(resource.labels(), Source::Config(layer));
                }
            }
        }
        resources
    }

    pub fn report(&self) -> Result<Vec<Entry>> {
        self.clone().resolve()?;
        let mut entries = Vec::new();
        RepoConfig::entries("", &self.sources(), &mut entries)?;
        for entry in &mut entries {
            entry.file = self.template_file(entry.layer, &entry.key);
        }
        Ok(entries)
    }

    fn template_file(&self, layer: Layer, key: &str) -> Option<std::path::PathBuf> {
        self.template_files
            .iter()
            .find(|(_, files_layer)| *files_layer == layer)
            .and_then(|(files, _)| files.get(key))
            .cloned()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn named<T: Clone>(
        &self,
        table: fn(&RepoConfig) -> &BTreeMap<String, T>,
    ) -> BTreeMap<String, (T, Layer)> {
        options::winners(&options::project(&self.sources(), table))
            .into_iter()
            .map(|(name, (value, layer))| (name.clone(), (value.clone(), layer)))
            .collect()
    }

    /// Highest layer first, the order provenance is looked up in.
    fn sources(&self) -> Vec<(&RepoConfig, Layer)> {
        self.layers
            .iter()
            .rev()
            .map(|(config, layer)| (config, *layer))
            .collect()
    }
}

fn follow_references(layers: &mut [RepoConfig]) -> Result<()> {
    same_as::follow(
        layers,
        |config| &config.same_as,
        |layers| Ok(serde_json::to_value(reference_targets(layers))?),
        "",
    )
}

fn reference_targets(layers: &[RepoConfig]) -> RepoConfig {
    let (mut base, repository) = levels(layers);
    base.merge(repository, Merge::RepositoryOverGlobal);
    base.agents.fill_reference_targets();
    base
}

/// The global level of `layers`, the built-in default, shared config and
/// global config merged, and the repository level, the worktree file and
/// local config.
fn levels(layers: &[RepoConfig]) -> (RepoConfig, RepoConfig) {
    let level = |layers: &[RepoConfig]| {
        let mut layers = layers.iter().cloned();
        let mut merged = layers.next().unwrap_or_default();
        for layer in layers {
            merged.merge(layer, Merge::SameLevel);
        }
        merged
    };
    let (global, repository) = layers.split_at(3);
    (level(global), level(repository))
}

/// The secrets of `settings` that agents receive: every one but those a
/// webhook trigger signs requests with, of `settings`, of the global
/// config's `global` triggers or that `layers` name, so that no agent can
/// sign its own and start spaces as the user.
pub(crate) fn agent_secrets(
    settings: &Settings,
    global: &crate::triggers::Triggers,
    excluded_global: &super::signing_secrets::Exclusions,
    layers: &ConfigLayers,
) -> crate::secrets::Secrets {
    let triggers = (settings.triggers.values()).chain(global.values());
    let signing: BTreeSet<&str> = (triggers.filter_map(|trigger| trigger.signing_secret()))
        .chain(layers.signing_secrets.iter().map(String::as_str))
        .collect();
    (settings.secrets.iter())
        .filter(|(name, _)| {
            !signing.contains(name.as_str()) && !excluded_global.contains(name.as_str())
        })
        .map(|(name, secret)| (name.clone(), secret.clone()))
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
impl RepoConfig {
    /// This config layered over `base`: an option set here wins, an omitted
    /// one falls through, and a named port, resource, pool or command
    /// replaces the one below it whole.
    pub fn over(self, mut base: Self) -> Self {
        base.merge(self, Merge::SameLevel);
        base
    }
}

impl Effective {
    pub(crate) fn new(
        settings: Settings,
        tools: crate::ai::Tools,
        proxies: BTreeMap<String, crate::proxy::Proxy>,
        agent_secrets: crate::secrets::Secrets,
    ) -> Self {
        let commands = |command: fn(&crate::ai::Tool) -> &Option<Vec<String>>| {
            tools
                .iter()
                .filter_map(|(name, agent)| Some((name.clone(), command(agent).clone()?)))
                .collect::<crate::named_commands::Commands>()
        };
        let launchers = commands(|agent| &agent.command);
        let resume_commands = commands(|agent| &agent.resume_command);
        Self {
            diagnostics: Vec::new(),
            agent_secrets,
            settings: Box::new(settings),
            tools,
            launchers,
            resume_commands,
            proxies,
        }
    }

    pub fn into_settings(self) -> Settings {
        *self.settings
    }

    /// `agent`'s launch profile; an agent no AI tool describes takes no
    /// arguments and changes nothing in its environment.
    pub fn launch(&self, agent: &Agent) -> &crate::ai::LaunchProfile {
        static NONE: LazyLock<crate::ai::LaunchProfile> = LazyLock::new(Default::default);
        self.tools
            .get(agent.name())
            .map_or(&NONE, |tool| &tool.launch)
    }

    /// Whether the new tab or session of a space started in `mode` takes
    /// the terminal: the mode's `focus`, else `terminal.focus`, while
    /// `None` follows the launch.
    pub fn focus(&self, mode: &modes::ModeName) -> Option<bool> {
        let configured = self.modes.get(mode.as_str()).and_then(|mode| mode.focus);
        configured.or(self.terminal.focus)
    }

    /// How many minutes an agent of `mode` may stay idle before Shoal wakes
    /// it; none when its mode never does. A mode only a Markdown file names,
    /// which the daemon's settings leave out, sets none.
    pub fn idle_wake_minutes(&self, mode: &modes::ModeName) -> Option<u64> {
        let mode = self.modes.get(mode.as_str())?;
        Some(mode.idle_wake_minutes).filter(|minutes| *minutes > 0)
    }

    pub fn model(
        &self,
        agent: &Agent,
        requested: crate::agent::ModelChoice,
    ) -> crate::agent::ModelChoice {
        let Some(tool) = self.tools.get(agent.name()) else {
            return requested;
        };
        let arguments = &tool.launch.arguments;
        requested
            .or(tool.model.clone())
            .or(crate::agent::ModelChoice {
                model: self
                    .agents
                    .model
                    .clone()
                    .filter(|_| arguments.model_args.is_some()),
                effort: self
                    .agents
                    .effort
                    .clone()
                    .filter(|_| arguments.effort_args.is_some()),
            })
    }

    /// Refuse `agent` as the gate unless it is an AI tool with a gate
    /// template that config does not turn off.
    pub fn check_gate_agent(&self, agent: &Agent) -> anyhow::Result<()> {
        let template = OneShot {
            key: "gate",
            verb: "be the gate",
            role: "make it the gate",
            set: |arguments| arguments.gate.is_some(),
        };
        self.check_one_shot(agent, &template)
    }

    fn check_one_shot(&self, agent: &Agent, template: &OneShot) -> anyhow::Result<()> {
        let name = agent.name();
        anyhow::ensure!(
            !self.turned_off(agent),
            "{name} is turned off: its [agents] entry sets enabled = false"
        );
        let tool = self
            .tools
            .get(name)
            .filter(|tool| tool.runs_as_agent)
            .with_context(|| format!("{name} is not an AI tool, so it cannot {}", template.verb))?;
        let key = template.key;
        anyhow::ensure!(
            (template.set)(&tool.launch.arguments),
            "{name} has no {key} template; set agents.profiles.{name}.{key} to {}",
            template.role
        );
        Ok(())
    }

    pub fn turned_off(&self, agent: &Agent) -> bool {
        self.tools
            .get(agent.name())
            .and_then(|tool| tool.enabled)
            .or(self.agents.enabled)
            == Some(false)
    }

    pub fn integration(&self, agent: &Agent) -> crate::ai::IntegrationKind {
        self.tools
            .get(agent.name())
            .map_or(crate::ai::IntegrationKind::None, |tool| tool.integration)
    }

    pub(crate) fn proxy(&self, agent: &Agent) -> Option<&crate::proxy::Proxy> {
        self.proxies.get(agent.name())
    }

    pub fn proxy_route(&self, agent: &Agent) -> crate::proxy::Route {
        self.proxy(agent)
            .map_or(crate::proxy::Route::Direct, crate::proxy::Proxy::route)
    }

    pub fn proxy_key(&self, agent: &Agent) -> Option<&crate::value::Value> {
        (self.proxy(agent)).and_then(|proxy| proxy.upstream.as_ref().and(proxy.key.as_ref()))
    }
}

struct OneShot {
    key: &'static str,
    verb: &'static str,
    role: &'static str,
    set: fn(&crate::ai::Arguments) -> bool,
}

#[cfg(test)]
mod tests;
