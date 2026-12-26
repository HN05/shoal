use super::requirements::{CacheRequirement, NeededCache, Patience, validate_requirements};
use crate::config::options::Options;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Setup)]
pub struct SetupConfig {
    pub command: Option<String>,
    #[option(default = true)]
    pub copy_ignored: Option<bool>,
    #[option(default = Vec::new())]
    pub copy_ignored_exclude: Option<Vec<String>>,
    /// Build tools whose usual setup the repository's workspaces share; an
    /// empty list turns off presets a lower layer names. Unset when no layer
    /// names presets.
    pub presets: Option<Vec<crate::config::presets::Preset>>,
    /// The caches new worktrees start from, beside the presets' warmed
    /// caches; an empty list turns off those a lower layer names.
    #[option(default = Vec::new())]
    pub caches: Option<Vec<CacheRequirement>>,
    /// The container image caches warm in, where this machine runs the
    /// repository's `[shoal, docker]` jobs.
    pub image: Option<String>,
}

impl Setup {
    /// The caches new worktrees start from: those `caches` names, then the
    /// presets' warmed caches.
    pub(super) fn worktree_caches(&self) -> Vec<NeededCache> {
        let presets = self.presets.as_deref().unwrap_or_default();
        let warmed = presets.iter().filter_map(|preset| preset.warmed_cache());
        let mut caches = self.caches.clone();
        let unnamed = warmed.filter(|name| !self.caches.iter().any(|named| named.name == *name));
        caches.extend(unnamed.map(CacheRequirement::from));
        (caches.iter())
            .map(|cache| cache.or_patience(Patience::OF_PREPARATION))
            .collect()
    }
}

impl SetupConfig {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some(image) = &self.image {
            ensure!(
                !image.is_empty()
                    && (image.chars()).all(|c| c.is_ascii_alphanumeric() || "._/:@-".contains(c)),
                "setup.image must name an image, such as rust:1.85: {image:?}"
            );
        }
        validate_requirements(self.caches.as_deref().unwrap_or_default())
    }
}
