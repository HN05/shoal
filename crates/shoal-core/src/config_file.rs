use std::{
    fs::{self, TryLockError},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::fsutil::{
    self,
    atomic::{Permissions, ReplaceOptions},
};

pub mod copies;
pub mod edits;
pub(crate) mod upgrade;
mod user_config;

use edits::Change;

pub use user_config::{keep_user_config_dirs, refuse_user_config};

pub fn edit(
    path: PathBuf,
    changes: &[Change],
    check: impl FnOnce(&str) -> Result<()>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let _lock = lock(&path)?;
    edit_held(path, changes, check)
}

pub(crate) fn edit_held(
    path: PathBuf,
    changes: &[Change],
    check: impl FnOnce(&str) -> Result<()>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let text = fsutil::read_optional(&path)
        .with_context(|| format!("read {}", path.display()))?
        .unwrap_or_default();
    let text = upgrade::upgrade(&text).unwrap_or(text);
    let edited = edits::apply(&text, changes)?;
    check(&edited)?;
    replace(path, &edited)
}

pub(crate) fn lock(path: &Path) -> Result<fs::File> {
    let file = lock_file(path)?;
    file.lock()?;
    Ok(file)
}

pub(crate) fn try_lock(path: &Path) -> Result<Option<fs::File>> {
    let file = lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn lock_file(path: &Path) -> Result<fs::File> {
    refuse_user_config(path)?;
    fs::create_dir_all(path.parent().context("config path has no parent")?)?;
    Ok(fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("toml.lock"))?)
}

pub(crate) fn replace(path: PathBuf, text: &str) -> Result<(PathBuf, Option<PathBuf>)> {
    let backup = path.with_extension("toml.backup");
    let kept = replace_keeping(&path, text, Some(&backup))?;
    Ok((path, kept.then_some(backup)))
}

fn replace_keeping(path: &Path, text: &str, backup: Option<&Path>) -> Result<bool> {
    refuse_user_config(path)?;
    let parent = path.parent().context("config path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let temporary = fsutil::atomic::prepare_atomic_write(
        path,
        text.as_bytes(),
        ReplaceOptions {
            permissions: Permissions::Temporary,
            sync: false,
        },
    )?;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        ensure!(
            !metadata.is_dir(),
            "config is a directory: {}",
            path.display()
        );
    }
    // The current entry stays in place until the replacement takes its name
    // at once, so a reader never finds it missing.
    let kept = backup.map(|backup| {
        keep_backup(path, backup)
            .with_context(|| format!("keep {} as {}", path.display(), backup.display()))
    });
    let kept = kept.transpose()?.unwrap_or(false);
    temporary
        .persist(path)
        .with_context(|| format!("install config at {}", path.display()))?;
    Ok(kept)
}

/// A symlink is kept as a symlink to the same target.
fn keep_backup(path: &Path, backup: &Path) -> std::io::Result<bool> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match fs::remove_file(backup) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if metadata.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(path)?, backup)?;
    } else {
        fs::copy(path, backup)?;
    }
    Ok(true)
}

pub(crate) fn install_at(path: &Path, packaged: &str) -> Result<bool> {
    refuse_user_config(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            std::io::Write::write_all(&mut file, packaged.as_bytes())
                .with_context(|| format!("write {}", path.display()))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error).with_context(|| format!("create {}", path.display())),
    }
}

#[cfg(test)]
mod tests;
