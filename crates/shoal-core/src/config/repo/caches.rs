use shoal_states::states;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

use super::requirements::{
    CacheRequirement, NeededCache, Patience, ensure_acyclic, ensure_defined, validate_requirements,
};
use crate::config::{presets::Preset, repo::RepoConfig};

states!(
    #[derive(Default)]
    CacheAccess {
        /// Every consumer uses one live directory at once.
        #[default]
        Shared => "shared",
        /// Every worktree works in a private clone of the latest warmed
        /// outputs.
        Copy => "copy",
        /// One consumer at a time uses the one directory. Others wait.
        Wait => "wait",
        /// One consumer at a time uses the one directory. Others get an empty
        /// one of their own until they end.
        None => "none",
    }
);

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cache {
    pub access: CacheAccess,
    /// The command that fills the cache from the default branch, in a
    /// worktree of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warm: Option<Warm>,
    /// The worktree-relative outputs a copy cache's worktrees start with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Whether the warming tool rebuilds what an `[env]` change affects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks_env: Option<bool>,
}

/// The command that warms a cache, with the caches it needs itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "WarmForm", into = "WarmForm")]
pub struct Warm {
    pub argv: Vec<String>,
    pub caches: Vec<CacheRequirement>,
}

/// How the config file writes a warm command.
#[derive(Deserialize, Serialize)]
#[serde(
    untagged,
    expecting = "an argument array, or a table with cmd and caches"
)]
enum WarmForm {
    Argv(Vec<String>),
    Table(WarmTable),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WarmTable {
    cmd: Vec<String>,
    #[serde(default)]
    caches: Vec<CacheRequirement>,
}

impl From<WarmForm> for Warm {
    fn from(form: WarmForm) -> Self {
        let (argv, caches) = match form {
            WarmForm::Argv(argv) => (argv, Vec::new()),
            WarmForm::Table(WarmTable { cmd, caches }) => (cmd, caches),
        };
        Self { argv, caches }
    }
}

impl From<Warm> for WarmForm {
    fn from(Warm { argv, caches }: Warm) -> Self {
        match caches.is_empty() {
            true => Self::Argv(argv),
            false => Self::Table(WarmTable { cmd: argv, caches }),
        }
    }
}

/// How a cache is warmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warming<'a> {
    Command(&'a [String]),
    Preset(Preset),
}

impl Cache {
    /// How the cache `name` is warmed, if at all: a preset's cache by the
    /// preset's commands, another by its `warm` command.
    pub fn warming<'a>(&'a self, name: &str) -> Option<Warming<'a>> {
        match Preset::warming(name) {
            Some(preset) => Some(Warming::Preset(preset)),
            None => (self.warm.as_ref()).map(|warm| Warming::Command(&warm.argv)),
        }
    }

    /// The caches its `warm` command needs.
    pub fn warm_requirements(&self) -> &[CacheRequirement] {
        (self.warm.as_ref()).map_or(&[], |warm| &warm.caches)
    }

    /// Whether each worktree has a private clone of it.
    pub fn is_copy(&self) -> bool {
        self.access == CacheAccess::Copy
    }

    /// Whether one consumer at a time has its directory.
    pub fn is_exclusive(&self) -> bool {
        match self.access {
            CacheAccess::Wait | CacheAccess::None => true,
            CacheAccess::Shared | CacheAccess::Copy => false,
        }
    }

    fn validate(&self) -> Result<()> {
        if let Some(Warm { argv: warm, caches }) = &self.warm {
            ensure!(
                !warm.is_empty() && warm.iter().all(|arg| !arg.contains('\0')),
                "warm must name a command and its arguments, such as [\"npm\", \"ci\"]"
            );
            ensure!(!warm[0].trim().is_empty(), "warm must name a command");
            validate_requirements(caches).context("invalid warm")?;
        }
        if !self.paths.is_empty() {
            ensure!(
                self.is_copy() && self.warm.is_some(),
                "paths need access = \"copy\" and a warm command"
            );
        }
        if self.tracks_env.is_some() {
            ensure!(
                self.is_copy() && self.warm.is_some(),
                "tracks_env needs access = \"copy\" and a warm command"
            );
        }
        for (index, path) in self.paths.iter().enumerate() {
            ensure!(
                inside_worktree(path),
                "paths entries must be relative paths inside the worktree: {path}"
            );
            for other in &self.paths[..index] {
                ensure!(
                    !overlap(path, other),
                    "paths entries overlap: {other} and {path}"
                );
            }
        }
        Ok(())
    }
}

impl super::Settings {
    /// The caches that warming fills, by name.
    pub fn warmed_caches(&self) -> impl Iterator<Item = (&str, &Cache, Warming<'_>)> {
        (self.caches.iter())
            .filter_map(|(name, cache)| Some((name.as_str(), cache, cache.warming(name)?)))
    }

    /// The caches each new worktree starts from, with how long its
    /// preparation waits for each to warm.
    pub fn worktree_caches(&self) -> Vec<NeededCache> {
        self.setup.worktree_caches()
    }

    /// Whether worktrees may take the outputs of the cache `name`: new ones
    /// start from it, or a configured command needs it.
    pub fn worktrees_take(&self, name: &str) -> bool {
        let commands = self.commands.values().flat_map(|entry| &entry.caches);
        (self.worktree_caches().iter()).any(|needed| needed.name == name)
            || commands.into_iter().any(|needed| needed.name == name)
    }

    /// The caches the configured command `name` needs.
    pub fn command_caches(&self, name: &str) -> Vec<NeededCache> {
        let entry = self.commands.get(name);
        needed(entry.map_or(&[], |entry| &entry.caches), Patience::OF_RUNS)
    }

    /// The caches a CI job starts from, as its worktree does.
    pub fn job_caches(&self) -> Vec<NeededCache> {
        let mut caches = self.worktree_caches();
        for needed in &mut caches {
            needed.patience = Patience::OF_RUNS;
        }
        caches
    }

    /// The caches the warming of `cache` needs.
    pub fn warming_caches(&self, cache: &str) -> Vec<NeededCache> {
        let requirements = (self.caches.get(cache)).map_or(&[][..], Cache::warm_requirements);
        needed(requirements, Patience::OF_WARMINGS)
    }
}

impl super::Settings {
    /// The exclusive caches the warming of `cache` writes: that cache and
    /// those its `warm` command needs.
    pub fn warming_exclusive(&self, cache: &str) -> Vec<String> {
        let needed = (self.caches.get(cache)).map_or(&[][..], Cache::warm_requirements);
        let named = (needed.iter().map(|needed| needed.name.as_str())).chain([cache]);
        let names: std::collections::BTreeSet<&str> = named
            .filter(|name| self.caches.get(*name).is_some_and(Cache::is_exclusive))
            .collect();
        names.into_iter().map(str::to_owned).collect()
    }
}

fn needed(requirements: &[CacheRequirement], default: Patience) -> Vec<NeededCache> {
    (requirements.iter())
        .map(|requirement| requirement.or_patience(default))
        .collect()
}

pub(super) fn validate_caches(caches: &BTreeMap<String, Cache>) -> Result<()> {
    for (name, cache) in caches {
        crate::validate::lowercase_name("cache", name)
            .with_context(|| format!("invalid configured cache name: {name}"))?;
        cache
            .validate()
            .with_context(|| format!("invalid cache {name}"))?;
    }
    Ok(())
}

/// The caches of `caches` and what each consumer in `config` names of them.
/// New worktrees start from caches that warm, each output is cloned whole,
/// so no two caches keep overlapping paths, and no warmings need each other.
pub(crate) fn validate_consumers(
    caches: &BTreeMap<String, Cache>,
    config: &RepoConfig,
) -> Result<()> {
    let setup = config.setup.caches.as_deref().unwrap_or_default();
    ensure_defined(caches, "setup.caches", setup)?;
    for CacheRequirement { name, .. } in setup {
        ensure!(
            !caches.get(name).is_some_and(Cache::is_exclusive),
            "setup.caches names {name}, whose access is exclusive: a workspace's agent and \
             terminals would keep it for as long as the workspace lasts; name it in the caches \
             of the commands that need it, or give it access = \"copy\""
        );
        ensure!(
            (caches.get(name).and_then(|cache| cache.warming(name))).is_some(),
            "setup.caches names {name}, which warms nothing: give [caches.{name}] a warm command"
        );
    }
    for (name, command) in &config.commands {
        ensure_defined(caches, &format!("commands.{name}.caches"), &command.caches)?;
    }
    for (name, cache) in caches {
        let consumer = format!("caches.{name}.warm.caches");
        ensure_defined(caches, &consumer, cache.warm_requirements())?;
    }
    ensure_acyclic(caches)?;
    ensure_disjoint(caches)
}

fn ensure_disjoint(caches: &BTreeMap<String, Cache>) -> Result<()> {
    let mut kept: Vec<(&str, &str)> = Vec::new();
    for (name, cache) in caches {
        for path in &cache.paths {
            if let Some((other, earlier)) = kept.iter().find(|(_, kept)| overlap(path, kept)) {
                anyhow::bail!("caches {other} and {name} both keep {earlier} and {path}");
            }
        }
        kept.extend(
            cache
                .paths
                .iter()
                .map(|path| (name.as_str(), path.as_str())),
        );
    }
    Ok(())
}

fn overlap(path: &str, other: &str) -> bool {
    Path::new(path).starts_with(other) || Path::new(other).starts_with(path)
}

pub(super) fn inside_worktree(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.contains('\0')
        && Path::new(path).components().all(
            |component| matches!(component, std::path::Component::Normal(name) if name != ".git"),
        )
}
