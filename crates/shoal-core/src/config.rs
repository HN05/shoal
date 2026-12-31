pub(crate) mod agents;
pub(crate) mod apps;
pub mod check;
pub mod daemon_log;
pub mod forges;
pub mod gate;
pub mod gateway;
pub mod git_profiles;
pub mod hooks;
pub mod machine;
pub(crate) mod mcp;
pub mod memory_limit;
pub mod modes;
pub mod overload;
mod parse;
mod runtime;
pub(crate) use parse::agents as agent_paths;
pub mod permissions;
pub mod presets;
pub(crate) mod proxies;
pub mod recovery;
pub mod repo;
pub mod resolve;
mod rex_layers;
pub(crate) mod same_as;
pub(crate) mod shared;
pub mod signing_secrets;
pub mod sources;
pub mod templates;
#[cfg(test)]
mod tests;
pub mod values;
mod write;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::paths::Paths;
pub(crate) use machine::Machine;
pub use machine::MachineLimit;
pub(crate) use repo::{AutoCleanup, Cleanup, MergedCleanup, Restore, Settings};
use repo::{ConfigLayers, RepoConfig};
pub use repo::{Herdr, Rex, Tmux, Zellij};
pub use repo::{Ports, Runner, Simulators};
pub use resolve::Effective;
use resolve::GlobalLayer;
pub use rex_layers::{RexLayer, RexSource};
pub use shared::Shared;
pub use shoal_protocol::config::options;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunLimit {
    #[default]
    Dynamic,
    Fixed(std::num::NonZeroU32),
    Unlimited,
}

impl Serialize for RunLimit {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Dynamic => serializer.serialize_str("dynamic"),
            Self::Fixed(value) => serializer.serialize_u32(value.get()),
            Self::Unlimited => serializer.serialize_str("none"),
        }
    }
}

impl<'de> Deserialize<'de> for RunLimit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Count(u32),
            Name(String),
        }

        match Raw::deserialize(deserializer)? {
            Raw::Count(value) => std::num::NonZeroU32::new(value)
                .map(Self::Fixed)
                .ok_or_else(|| serde::de::Error::custom("the limit must be positive")),
            Raw::Name(name) => match name.as_str() {
                "dynamic" => Ok(Self::Dynamic),
                "none" | "unlimited" => Ok(Self::Unlimited),
                _ => Err(serde::de::Error::custom(
                    "the limit must be a positive number, 'dynamic', or 'none'",
                )),
            },
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub diagnostics: Vec<recovery::Diagnostic>,
    pub(crate) global_files: [Option<PathBuf>; 2],
    pub(crate) signing_secrets: signing_secrets::Exclusions,
    pub machine: Machine,
    pub repository: RepoConfig,
    pub(crate) template_files: modes::Files,
    pub(crate) shared: RepoConfig,
    pub(crate) shared_template_files: modes::Files,
}

impl Ports {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_port_range(Some(self.start), Some(self.end))
    }
}

/// Agent directories are absolute or under the home directory (`~/`), since
/// agents run in different working directories.
pub(crate) fn validate_agent_dirs(directories: &[String]) -> Result<()> {
    for directory in directories {
        ensure!(
            Path::new(directory).is_absolute() || directory.starts_with("~/"),
            "agents.dirs entry {directory} must be an absolute path or start with ~/"
        );
    }
    Ok(())
}

/// The bounds one layer states; a range split across layers is checked
/// again once they combine.
pub(crate) fn validate_port_range(start: Option<u16>, end: Option<u16>) -> Result<()> {
    crate::config_error::ensure(
        "ports.start",
        start != Some(0),
        format_args!("ports.start must be between 1 and 65535"),
    )?;
    if let (Some(start), Some(end)) = (start, end) {
        crate::config_error::ensure_combination(
            &[&["ports", "end"], &["ports", "start"]],
            start <= end,
            format_args!("ports.start/end must specify a nonempty range"),
        )?;
    }
    Ok(())
}

impl Cleanup {
    pub fn grace(&self) -> Duration {
        Duration::from_secs(self.grace_minutes * 60)
    }
}

impl AutoCleanup {
    pub fn delay(&self) -> Option<Duration> {
        self.enabled
            .then(|| Duration::from_secs(self.idle_minutes * 60))
    }
}

pub(crate) fn validate_idle_minutes(key: &str, minutes: u64) -> Result<()> {
    crate::config_error::ensure(
        key,
        minutes > 0 && minutes <= 525600,
        format_args!("{key} must be between 1 and 525600"),
    )
}

impl Restore {
    pub fn retention(&self) -> Duration {
        Duration::from_secs(self.retention_days * 24 * 3600)
    }

    pub fn archive_max_bytes(&self) -> u64 {
        self.archive_max_mb * 1024 * 1024
    }
}

impl MergedCleanup {
    pub fn delay(&self) -> Option<Duration> {
        self.enabled
            .then(|| Duration::from_secs(self.idle_minutes * 60))
    }
}

impl Config {
    /// Parent of every repository directory: `<root>/<repo>/` holds the
    /// repository's URL clone as `.checkout` and its workspaces as siblings.
    pub fn root_dir(&self, paths: &Paths) -> Result<PathBuf> {
        let Some(path) = &self.machine.root_dir else {
            return Ok(paths.home.join("shoal"));
        };
        let path = crate::fsutil::home::expand_home(path, &paths.home);
        ensure!(
            path.is_absolute(),
            "machine.root_dir must be an absolute path or start with ~/"
        );
        Ok(path)
    }

    pub fn path(paths: &Paths) -> PathBuf {
        Self::path_in(&paths.config_home)
    }

    pub(crate) fn path_in(config_home: &Path) -> PathBuf {
        config_home.join("shoal/config.toml")
    }

    /// The global files' values for the options a repository may override,
    /// the shared config's below this machine's, without their triggers,
    /// which are their own and never a repository's.
    pub fn global_layers(&self) -> [GlobalLayer; 2] {
        let layer = |config: &RepoConfig, files: &modes::Files| GlobalLayer {
            config: RepoConfig {
                triggers: Default::default(),
                ..config.clone()
            },
            files: files.clone(),
        };
        [
            layer(&self.shared, &self.shared_template_files),
            layer(&self.repository, &self.template_files),
        ]
    }

    /// The global files' triggers, each starting in the repository it
    /// names or in a space without one; this machine's file replaces a
    /// shared trigger of the same name.
    pub fn triggers(&self) -> crate::triggers::Triggers {
        let mut triggers = self.shared.triggers.clone();
        triggers.extend(self.repository.triggers.clone());
        triggers
    }

    pub fn global_settings(&self) -> Result<Settings> {
        resolve::Stack::new(self, &ConfigLayers::default())?.resolve()
    }

    pub fn tools(&self) -> Result<crate::ai::Tools> {
        let settings = self.global_settings()?;
        Ok(crate::ai::tools(&settings.agents.describe()))
    }

    #[cfg(test)]
    pub(crate) fn parse(text: &str, paths: &Paths) -> Result<Self> {
        Self::parse_over(text, &Shared::default(), paths)
    }

    pub(crate) fn parse_over(text: &str, shared: &Shared, paths: &Paths) -> Result<Self> {
        Self::checked(shared, Some(parse::global(text)?), paths)
    }

    /// The config of `own`, this machine's global file, over `shared`, or
    /// of the shared config alone, as a machine whose own file sets nothing
    /// reads it, once its values are valid together.
    fn checked(shared: &Shared, own: Option<parse::GlobalFile>, paths: &Paths) -> Result<Self> {
        Self::checked_with(shared, own, paths, modes::fill)
    }

    fn checked_with(
        shared: &Shared,
        own: Option<parse::GlobalFile>,
        paths: &Paths,
        mut fill: impl FnMut(&mut RepoConfig, &[PathBuf]) -> Result<modes::Files>,
    ) -> Result<Self> {
        let [shared_directory, own_directory] = template_directories(paths)?;
        let directories = [
            Some(shared_directory),
            own.is_some().then_some(own_directory),
        ];
        let own = own.unwrap_or_default();
        let mut config = Self {
            machine: Machine::layered(shared.machine.clone(), own.machine)?,
            repository: own.repository,
            shared: shared.repository.clone(),
            ..Default::default()
        };
        config.validate(paths)?;
        // A global file is complete with the mode and rule files beside it:
        // its bounds must combine with the built-in defaults, so
        // `config set ports.end 4000` is refused rather than failing every
        // later command, and its modes may name rules only a file defines.
        // The config keeps what it says itself, as `config set` writes it.
        let mut layers = config.global_layers();
        for (layer, directory) in layers.iter_mut().zip(directories) {
            if let Some(directory) = directory {
                layer.files = fill(&mut layer.config, &[directory])?;
            }
        }
        let resolved = config.resolve_over(layers.clone(), &ConfigLayers::default())?;
        crate::config_error::at(&["modes"], modes::check(&resolved.modes, &resolved.rules))?;
        let [shared, own] = layers;
        config.shared_template_files = shared.files;
        config.template_files = own.files;
        Ok(config)
    }

    pub fn from_toml(text: &str) -> Result<Self> {
        let parse::GlobalFile {
            machine,
            repository,
        } = parse::global(text)?;
        Ok(Self {
            machine: machine.read()?,
            repository,
            ..Default::default()
        })
    }

    fn validate(&self, paths: &Paths) -> Result<()> {
        let machine = &self.machine;
        let layers = [&self.shared, &self.repository];
        for layer in layers {
            layer.validate()?;
        }
        crate::config_error::at(
            &["triggers"],
            crate::triggers::validate_global(&self.triggers()),
        )?;
        crate::config_error::at(
            &["machine", "proxies"],
            crate::config::proxies::validate(&machine.proxies),
        )?;
        crate::config_error::at(&["machine", "root_dir"], self.root_dir(paths))?;
        crate::config_error::at(
            &["machine", "labels"],
            shoal_protocol::labels::Owner::Machine.check(&machine.labels),
        )?;
        crate::config_error::at(&["machine", "overload"], machine.overload.validate())?;
        crate::config_error::at(&["machine", "simulators"], machine.simulators.validate())?;
        crate::config_error::at(
            &["machine", "git_profiles"],
            machine.git_profiles.validate(),
        )?;
        crate::config_error::at(&["machine", "forges"], machine.forges.validate())?;
        crate::config_error::at(&["machine", "app_store"], machine.app_store.validate())?;
        crate::config_error::at(&["machine", "gateway"], machine.gateway.validate())?;
        crate::config_error::at(
            &["machine", "sources"],
            sources::enabled(&machine.sources, &paths.home),
        )?;
        crate::config_error::at(
            &["machine", "skills"],
            machine.skills.validate(&machine.sources),
        )?;
        Ok(())
    }

    pub(crate) fn resolve_checked(
        &self,
        layers: &ConfigLayers,
        paths: &Paths,
    ) -> Result<Effective> {
        let global = self.filled_layers(template_directories(paths)?.map(Some))?;
        let settings = self.resolve_over(global, layers)?;
        modes::check(&settings.modes, &settings.rules)?;
        Ok(settings)
    }

    fn filled_layers(&self, directories: [Option<PathBuf>; 2]) -> Result<[GlobalLayer; 2]> {
        let mut layers = self.global_layers();
        for (layer, directory) in layers.iter_mut().zip(directories) {
            if let Some(directory) = directory {
                layer.fill(&directory)?;
            }
        }
        Ok(layers)
    }

    fn resolve_over(&self, global: [GlobalLayer; 2], layers: &ConfigLayers) -> Result<Effective> {
        let settings = resolve::Stack::over(global, layers)?.resolve()?;
        for (path, name) in [
            (&["git_profile"][..], &settings.git_profile),
            (&["agents", "git_profile"][..], &settings.agents.git_profile),
        ] {
            if let Some(name) = name {
                crate::config_error::at(path, self.machine.git_profiles.profile(name))?;
            }
        }
        let agents = settings.agents.describe();
        crate::config_error::at(&["agents"], crate::ai::validate(&agents))?;
        crate::config_error::at(
            &["agents"],
            crate::config::proxies::validate_references(&agents, &self.machine.proxies),
        )?;
        let tools = crate::ai::tools(&agents);
        crate::config_error::at(
            &["agents"],
            crate::config::proxies::validate_routes(&tools, &self.machine.proxies),
        )?;
        let proxies = crate::config::proxies::routes(&tools, &self.machine.proxies);
        let agent_secrets =
            resolve::agent_secrets(&settings, &self.triggers(), &self.signing_secrets, layers);
        Ok(Effective::new(settings, tools, proxies, agent_secrets))
    }
}

/// The global config read at launch and the settings it yields under the
/// repository `layers`. The global config is read now, so launch defaults
/// follow it without a daemon restart.
pub fn configuration(paths: &Paths, layers: &ConfigLayers) -> Result<(Config, Effective)> {
    let config = Config::load_with_templates(paths)?;
    let settings = config.resolve(layers)?;
    // With every layer's mode and rule files read, a launch refuses a mode
    // naming a rule none defines before it creates anything.
    modes::check(&settings.modes, &settings.rules)?;
    Ok((config, settings))
}

fn template_directories(paths: &Paths) -> Result<[PathBuf; 2]> {
    let path = Config::path(paths);
    let directory = path.parent().context("config has no directory")?;
    Ok([Shared::directory(paths), directory.to_owned()])
}

/// The text of the global config file at `path`, in the shape this Shoal
/// reads; empty while there is no file.
fn read_file(path: &Path) -> Result<String> {
    let text =
        crate::fsutil::read_optional(path).with_context(|| format!("read {}", path.display()))?;
    Ok(crate::config_file::upgrade::upgraded(
        path,
        text.unwrap_or_default(),
    ))
}

/// Named templates shipped in this binary, independent of the source checkout:
/// one per file in `configs/`, named by its stem, as a test checks. A literal
/// list rather than a build script keeps Cargo's freshness of this crate by
/// content, which CI relies on (docs/ci.md).
pub const PACKAGED: &[(&str, &str)] = &[("default", include_str!("../configs/default.toml"))];
