//! The config files on disk and how they change safely: edits hold a lock,
//! preserve the file's formatting, save only what their caller's check
//! accepts and keep the previous file as a backup. A development build
//! leaves the user's own config directory to the installed Shoal. What the
//! settings are, and which writes are valid, `config` decides.
use std::{
    fs,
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

/// Apply `changes` to the file at `path` and save the result once `check`
/// accepts it.
pub fn edit(
    path: PathBuf,
    changes: &[Change],
    check: impl FnOnce(&str) -> Result<()>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let _lock = lock(&path)?;
    edit_held(path, changes, check)
}

/// [`edit`] while the caller holds `path`'s edit lock.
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

/// Hold `path`'s edit lock while the returned file lives.
pub(crate) fn lock(path: &Path) -> Result<fs::File> {
    let file = lock_file(path)?;
    fs2::FileExt::lock_exclusive(&file)?;
    Ok(file)
}

/// [`lock`] when nothing holds it now, this process included; none while
/// it is held.
pub(crate) fn try_lock(path: &Path) -> Result<Option<fs::File>> {
    let file = lock_file(path)?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(Some(file)),
        Err(error) if error.kind() == fs2::lock_contended_error().kind() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The file whose lock guards edits of the config file at `path`.
fn lock_file(path: &Path) -> Result<fs::File> {
    refuse_user_config(path)?;
    fs::create_dir_all(path.parent().context("config path has no parent")?)?;
    Ok(fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("toml.lock"))?)
}

/// Replace `path` with `text`, keeping the previous file as `<path>.backup`.
/// Returns the path and the backup, if one was made.
pub(crate) fn replace(path: PathBuf, text: &str) -> Result<(PathBuf, Option<PathBuf>)> {
    let backup = path.with_extension("toml.backup");
    let kept = replace_keeping(&path, text, Some(&backup))?;
    Ok((path, kept.then_some(backup)))
}

/// Replace `path` with `text`, first leaving a copy of the previous file
/// at `backup`, when given. Whether there was a file to keep.
fn replace_keeping(path: &Path, text: &str, backup: Option<&Path>) -> Result<bool> {
    refuse_user_config(path)?;
    let parent = path.parent().context("config path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    // Prepare the complete replacement before touching the user's current file.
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

/// Leave a copy of `path` at `backup`, replacing whatever is there without
/// following it: a symlink is kept as a symlink to the same target. Whether
/// there was a `path` to keep.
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

/// Write `packaged` at `path` unless a file already exists there. Whether
/// this call created it.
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
