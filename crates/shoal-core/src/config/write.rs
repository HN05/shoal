//! The global config's writes, each checked against the config it leaves;
//! those that replace a file hold its edit lock.
use std::{fs, path::PathBuf};

use anyhow::{Context, Result};

use super::{Config, PACKAGED, Shared};
use crate::{
    config_file,
    config_file::edits::{Change, Edits},
    fsutil,
    paths::Paths,
};

impl Config {
    /// Write the commented template unless a config file already exists.
    /// Returns the path and whether this call created it.
    pub fn install(paths: &Paths) -> Result<(PathBuf, bool)> {
        let path = Self::path(paths);
        let created = config_file::install_at(&path, packaged("default")?)?;
        Ok((path, created))
    }

    /// Write a fresh template, first moving any existing file to
    /// `config.toml.backup` (replacing an older backup). Returns the path and
    /// the backup, if one was made.
    pub fn reset(paths: &Paths) -> Result<(PathBuf, Option<PathBuf>)> {
        Self::install_named(paths, "default")
    }

    pub fn edit(paths: &Paths, changes: &[Change]) -> Result<(PathBuf, Option<PathBuf>)> {
        Self::apply_edits(paths, &Edits::Settings(changes.to_vec()))
    }

    pub fn apply_edits(paths: &Paths, changes: &Edits) -> Result<(PathBuf, Option<PathBuf>)> {
        // Each file's edits check it against the other, which no edit may
        // change meanwhile.
        let _locks = lock_global_files(paths)?;
        let shared = Shared::load(paths)?;
        config_file::edit_held(Self::path(paths), changes, |edited| {
            Self::parse_over(edited, &shared, paths)
                .map(drop)
                .context("invalid edited config")
        })
    }

    pub fn edit_shared(paths: &Paths, changes: &[Change]) -> Result<(PathBuf, Option<PathBuf>)> {
        let _locks = lock_global_files(paths)?;
        let own = Self::path(paths);
        let own = fsutil::read_optional(&own)
            .with_context(|| format!("read {}", own.display()))?
            .unwrap_or_default();
        config_file::edit_held(
            Shared::path(paths),
            &Edits::Settings(changes.to_vec()),
            |edited| {
                let shared =
                    Shared::parse(edited, paths).context("invalid edited shared config")?;
                Self::parse_over(&own, &shared, paths)
                    .map(drop)
                    .context("the edited shared config does not combine with this machine's config")
            },
        )
    }

    pub fn install_named(paths: &Paths, name: &str) -> Result<(PathBuf, Option<PathBuf>)> {
        let text = packaged(name)?;
        let _locks = lock_global_files(paths)?;
        Self::parse_over(text, &Shared::load(paths)?, paths)
            .with_context(|| format!("validate packaged config {name}"))?;
        config_file::replace(Self::path(paths), text)
    }

    /// [`Self::load`] under both files' edit locks, so a concurrent edit is
    /// read whole rather than while its file is moved aside. A build that
    /// may not write the files reads them without the locks, whose files it
    /// would create there.
    pub fn load_settled(paths: &Paths) -> Result<Self> {
        Shared::migrate(paths)?;
        let writable = config_file::refuse_user_config(&Self::path(paths)).is_ok();
        let _locks = writable
            .then(|| -> Result<_> {
                Ok((
                    config_file::lock(&Self::path(paths))?,
                    config_file::lock(&Shared::path(paths))?,
                ))
            })
            .transpose()?;
        Self::load(paths)
    }
}

/// Hold the edit locks of the global config and the shared config while
/// the returned files live. Every holder of both takes the global file's
/// first, so none waits on another that waits for it.
fn lock_global_files(paths: &Paths) -> Result<(fs::File, fs::File)> {
    Shared::migrate(paths)?;
    let locks = (
        config_file::lock(&Config::path(paths))?,
        config_file::lock(&Shared::path(paths))?,
    );
    // Loading them under these locks cannot take them to upgrade them.
    config_file::upgrade::upgrade_held(&Config::path(paths))?;
    config_file::upgrade::upgrade_held(&Shared::path(paths))?;
    Ok(locks)
}

fn packaged(name: &str) -> Result<&'static str> {
    PACKAGED
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, text)| *text)
        .with_context(|| format!("unknown packaged config: {name}"))
}

#[cfg(test)]
mod tests;
