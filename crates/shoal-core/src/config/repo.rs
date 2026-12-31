use crate::config_error::at;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::config::{hooks::HookCommand, options::Options};

mod alerts;
mod app;
mod caches;
mod ci;
mod cleanup;
mod committed;
mod conflicts;
mod containers;
mod contents;
mod hooks;
mod issue;
mod load;
mod merge;
mod ports;
mod pr;
mod priority;
mod requirements;
mod review;
mod runner;
mod setup;
mod simulators;
mod sleep;
mod terminal;
mod validation;

pub use crate::config::agents::{AgentConfig, AgentSettings};
pub(crate) use alerts::*;
pub use app::*;
pub use caches::*;
pub(crate) use ci::*;
pub(crate) use cleanup::*;
pub use committed::*;
pub(crate) use conflicts::*;
pub(crate) use containers::*;
pub use contents::Contents;
pub(crate) use hooks::*;
pub(crate) use issue::*;
pub use load::*;
pub use merge::*;
pub use ports::*;
pub(crate) use pr::*;
pub(crate) use priority::*;
pub(crate) use requirements::validate_requirements;
pub use requirements::{CacheRequirement, NeededCache, Patience};
pub use review::*;
pub use runner::*;
pub use setup::*;
pub(crate) use shoal_protocol::config::repo::ConfigLayer;
pub use shoal_protocol::{config::repo::ConflictPolicy, containers::ContainerStart};
pub use simulators::*;
pub(crate) use sleep::*;
pub use terminal::*;

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Settings)]
pub struct RepoConfig {
    #[option(labels)]
    #[serde(skip_serializing_if = "shoal_protocol::labels::Labels::is_empty")]
    pub labels: shoal_protocol::labels::Labels,
    #[option(named)]
    pub commands: crate::named_commands::CommandEntries,
    pub git_profile: Option<String>,
    #[option(section)]
    pub agents: AgentConfig,
    #[option(section)]
    pub app: AppConfig,
    #[option(named_sections)]
    pub apps: BTreeMap<String, crate::config::apps::AppTable>,
    #[option(named_sections, default = crate::config::modes::built_in_modes())]
    pub modes: BTreeMap<String, crate::config::modes::ModeConfig>,
    #[option(named_sections, default = crate::config::modes::built_in_rules())]
    pub rules: BTreeMap<String, crate::config::modes::RuleConfig>,
    #[option(section)]
    pub terminal: TerminalConfig,
    #[option(section)]
    pub setup: SetupConfig,
    #[option(section)]
    pub hooks: HooksConfig,
    #[option(section)]
    pub ports: PortsConfig,
    #[option(named, resolve = preset_environment)]
    pub env: BTreeMap<String, String>,
    #[option(named, resolve = preset_caches)]
    pub caches: BTreeMap<String, Cache>,
    #[option(named_sections, resolve = crate::config::mcp::resolve -> crate::config::mcp::Servers)]
    pub(crate) mcp: BTreeMap<String, crate::config::mcp::ServerConfig>,
    #[option(named)]
    pub demos: BTreeMap<String, shoal_protocol::demos::Demo>,
    /// Machine-specific, so the global config or local config sets it, never
    /// the worktree file.
    #[option(named)]
    pub secrets: crate::secrets::Secrets,
    #[option(resources)]
    pub resources: BTreeMap<String, crate::resources::Configured>,
    #[option(resources)]
    pub resource_pools: BTreeMap<String, crate::resources::PoolConfig>,
    #[option(section)]
    pub simulators: SimulatorsConfig,
    #[option(section)]
    pub containers: ContainersConfig,
    #[option(section)]
    pub cleanup: CleanupConfig,
    #[option(section)]
    pub sleep: SleepConfig,
    #[option(section)]
    pub pr: PrConfig,
    #[option(section)]
    pub issue: IssueConfig,
    #[option(section)]
    pub priority: PriorityConfig,
    #[option(section)]
    pub review: ReviewConfig,
    #[option(section)]
    pub gate: crate::config::gate::GateConfig,
    #[option(section)]
    pub alerts: AlertsConfig,
    #[option(section)]
    pub merge: MergeConfig,
    #[option(section)]
    pub ci: CiConfig,
    #[option(section)]
    pub conflicts: ConflictsConfig,
    #[option(section)]
    pub(crate) permissions: crate::config::permissions::PermissionsConfig,
    #[option(section)]
    pub runner: RunnerConfig,
    /// What starts agents on its own, by name. A repository's triggers
    /// start in it; the global config's are its own, never a repository's.
    #[option(named)]
    pub triggers: crate::triggers::Triggers,
    #[serde(
        default,
        skip_serializing_if = "crate::config::same_as::References::is_empty"
    )]
    #[option(references)]
    pub(crate) same_as: crate::config::same_as::References,
}

fn preset_environment(
    env: BTreeMap<String, String>,
    config: &RepoConfig,
) -> Result<BTreeMap<String, String>> {
    let presets = config.setup.presets.as_deref().unwrap_or_default();
    Ok(crate::config::presets::environment(presets, env))
}

fn preset_caches(
    caches: BTreeMap<String, Cache>,
    config: &RepoConfig,
) -> Result<BTreeMap<String, Cache>> {
    let presets = config.setup.presets.as_deref().unwrap_or_default();
    let caches = crate::config::presets::caches(presets, caches);
    validate_consumers(&caches, config).context("invalid cache requirements")?;
    Ok(caches)
}

impl RepoConfig {
    pub fn normalize(&self) -> Vec<String> {
        self.rules
            .iter()
            .filter(|(_, rule)| {
                (rule.text.as_deref()).is_some_and(crate::config::templates::repeats_guidance)
            })
            .map(|(name, _)| {
                format!(
                    "rules.{name}.text repeats Shoal's built-in guidance, which every launch \
                     already receives; keep only your additions"
                )
            })
            .collect()
    }

    pub(crate) fn validate_resources(&self) -> Result<()> {
        validation::resources(self)
    }

    /// Each option's value on its own; layers combine into settings that
    /// [`Stack::resolve`](crate::config::resolve::Stack::resolve) checks again.
    pub(crate) fn validate(&self) -> Result<()> {
        at(
            &["commands"],
            crate::named_commands::validate_entries(&self.commands),
        )?;
        at(
            &["labels"],
            shoal_protocol::labels::Owner::Repository.check(&self.labels),
        )?;
        at(&["agents"], self.agents.validate())?;
        at(&["modes"], crate::config::modes::validate(self))?;
        for (path, name) in [
            (&["git_profile"][..], &self.git_profile),
            (&["agents", "git_profile"][..], &self.agents.git_profile),
        ] {
            if let Some(name) = name {
                at(path, crate::validate::name("git profile", name))?;
            }
        }
        for &kind in crate::config::hooks::HookKind::ALL {
            crate::config_error::key(kind.key(), kind.validate(kind.repository_command(self)))?;
        }
        at(&["containers"], self.containers.validate())?;
        at(&["cleanup"], self.cleanup.validate())?;
        at(&["alerts"], self.alerts.validate())?;
        at(&["gate"], self.gate.validate())?;
        at(&["ci"], self.ci.validate())?;
        at(&["conflicts"], self.conflicts.validate())?;
        at(&["merge"], self.merge.validate())?;
        at(&["runner"], self.runner.validate())?;
        at(
            &["ports"],
            crate::config::validate_port_range(self.ports.start, self.ports.end),
        )?;
        for (name, definition) in &self.ports.definitions {
            at(
                &["ports", name],
                crate::validate::lowercase_name("port", name)
                    .with_context(|| format!("invalid configured port name: {name}")),
            )?;
            at(
                &["ports", name, "port"],
                (|| {
                    ensure!(
                        definition.port != Some(0),
                        "configured port {name} cannot use port zero"
                    );
                    Ok(())
                })(),
            )?;
        }
        self.validate_resources()?;
        at(&["triggers"], crate::triggers::validate(&self.triggers))?;
        at(
            &["env"],
            crate::env::validate_configured_environment(&self.env),
        )?;
        for (name, value) in &self.env {
            at(
                &["env", name],
                crate::placeholders::refuse_renamed(format_args!("env.{name}"), value),
            )?;
        }
        at(
            &["agents", "dirs"],
            crate::config::validate_agent_dirs(self.agents.dirs.as_deref().unwrap_or_default()),
        )?;
        at(&["caches"], validate_caches(&self.caches))?;
        at(&["mcp"], crate::config::mcp::validate(&self.mcp))?;
        at(&["demos"], shoal_protocol::demos::validate(&self.demos))?;
        at(
            &["setup", "presets"],
            crate::config::presets::validate(self.setup.presets.as_deref().unwrap_or_default()),
        )?;
        at(&["secrets"], crate::secrets::validate(&self.secrets))?;
        at(&["setup"], self.setup.validate())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
