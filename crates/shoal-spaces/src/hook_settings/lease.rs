use std::path::PathBuf;

use anyhow::{Result, bail};
use shoal_core::config::recovery::Diagnostic;

use crate::config::{Config, Shared, repo::ConfigLayers};
use crate::hooks::HookKind;
use crate::paths::Paths;

pub(super) fn config_files(paths: &Paths, layers: &ConfigLayers) -> Vec<PathBuf> {
    [
        Some(Config::path(paths)),
        Some(Shared::path(paths)),
        layers.worktree_path.clone(),
        layers.shared_path.clone(),
        layers.local_path.clone(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(super) fn ensure_readable(
    kind: HookKind,
    rejected: Option<&str>,
    diagnostics: &[Diagnostic],
    files: &[PathBuf],
) -> Result<()> {
    if !matches!(
        kind,
        HookKind::PostResourceAcquire | HookKind::PreResourceRelease
    ) {
        return Ok(());
    }
    if let Some(rejected) = rejected {
        bail!(
            "the worktree's config file may name the {} hook, and the current format rejects it; fix the file first: {rejected}",
            kind.key()
        );
    }
    let key: Vec<_> = kind.key().split('.').map(str::to_owned).collect();
    if let Some(diagnostic) = diagnostics.iter().find(|diagnostic| {
        files.contains(&diagnostic.file)
            && (diagnostic.setting.starts_with(&key) || key.starts_with(&diagnostic.setting))
    }) {
        bail!(
            "config recovery ignored {} in {}; fix the file before changing the resource lease: {}",
            kind.key(),
            diagnostic.file.display(),
            diagnostic.reason
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
