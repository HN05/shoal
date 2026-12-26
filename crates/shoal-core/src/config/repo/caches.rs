use shoal_states::states;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

use crate::config::presets::Preset;

states!(
    #[derive(Default)]
    CacheAccess {
        /// Every consumer uses one live directory at once.
        #[default]
        Shared => "shared",
        /// Every worktree works in a private clone of the latest warmed
        /// outputs.
        Copy => "copy",
    }
);

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cache {
    pub access: CacheAccess,
    /// The command that fills the cache from the default branch, in a
    /// worktree of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warm: Option<Vec<String>>,
    /// The worktree-relative outputs a copy cache's worktrees start with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Whether the warming tool rebuilds what an `[env]` change affects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks_env: Option<bool>,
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
            None => self.warm.as_deref().map(Warming::Command),
        }
    }

    /// Whether each worktree has a private clone of it.
    pub fn is_copy(&self) -> bool {
        self.access == CacheAccess::Copy
    }

    fn validate(&self) -> Result<()> {
        if let Some(warm) = &self.warm {
            ensure!(
                !warm.is_empty() && warm.iter().all(|arg| !arg.contains('\0')),
                "warm must name a command and its arguments, such as [\"npm\", \"ci\"]"
            );
            ensure!(!warm[0].trim().is_empty(), "warm must name a command");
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
    /// The caches new worktrees start from that warming fills, by name.
    pub fn warmed_caches(&self) -> impl Iterator<Item = (&str, &Cache, Warming<'_>)> {
        (self.setup.worktree_caches().into_iter()).filter_map(|name| {
            let (name, cache) = self.caches.get_key_value(name)?;
            Some((name.as_str(), cache, cache.warming(name)?))
        })
    }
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

/// The caches of `caches` that new worktrees start from, `setup` naming
/// those beside the presets' warmed caches, as `setup.caches` says. Each
/// names a cache that warms, each output is cloned whole, so no two caches
/// keep overlapping paths, and a warmed cache serves no worktree unless
/// setup names it.
pub(crate) fn validate_setup_caches(
    caches: &BTreeMap<String, Cache>,
    setup: &[String],
) -> Result<()> {
    for name in setup {
        let cache = caches.get(name);
        ensure!(
            cache.is_some(),
            "setup.caches names {name}, which no [caches.{name}] defines"
        );
        ensure!(
            cache.and_then(|cache| cache.warming(name)).is_some(),
            "setup.caches names {name}, which warms nothing: give [caches.{name}] a warm command"
        );
    }
    for (name, cache) in caches {
        ensure!(
            cache.warm.is_none() || setup.contains(name),
            "caches.{name} warms, but setup.caches does not name it"
        );
    }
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
