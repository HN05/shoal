use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::{keep_backup, lock, refuse_user_config, replace_keeping};

pub struct Held {
    _lock: fs::File,
}

pub fn hold(path: &Path) -> Result<Held> {
    let _lock = lock(path)?;
    Ok(Held { _lock })
}

impl Held {
    pub fn write(&self, path: &Path, text: Option<&str>, keep: bool) -> Result<Option<PathBuf>> {
        let backup = keep.then(|| backup_of(path));
        let kept = match text {
            Some(text) => replace_keeping(path, text, backup.as_deref())?,
            None => remove_keeping(path, backup.as_deref())?,
        };
        Ok(backup.filter(|_| kept))
    }
}

fn remove_keeping(path: &Path, backup: Option<&Path>) -> Result<bool> {
    refuse_user_config(path)?;
    let kept = backup.map(|backup| {
        keep_backup(path, backup)
            .with_context(|| format!("keep {} as {}", path.display(), backup.display()))
    });
    let kept = kept.transpose()?.unwrap_or(false);
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("remove {}", path.display()))
        }
        _ => Ok(kept),
    }
}

fn backup_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".backup");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests;
