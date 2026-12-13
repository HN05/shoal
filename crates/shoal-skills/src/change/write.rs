use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use shoal_core::fsutil::atomic::{self, Permissions, ReplaceOptions};

use super::Files;
use crate::skill::{File, SKILL_FILE};

pub(crate) fn change_folder(
    folder: &Path,
    held: Option<&Files>,
    files: Option<&Files>,
) -> Result<()> {
    let empty = Files::new();
    let (held, files) = (held.unwrap_or(&empty), files.unwrap_or(&empty));
    let replacements = check_destinations(folder, held, files)?;
    // `SKILL.md` comes first and goes last: the folder reads as the skill
    // while any of its other files is there, so a change cut off midway is
    // found, and finished, by running it again.
    let (skill_file, others): (Vec<_>, Vec<_>) =
        files.iter().partition(|(path, _)| *path == SKILL_FILE);
    for (path, file) in skill_file.into_iter().chain(others) {
        if let Some(plan) = replacements.get(path) {
            plan.remove()?;
        }
        write_file(folder, path, file, held)?;
    }
    let dropped = (held.keys()).filter(|path| !files.contains_key(*path));
    let (skill_file, others): (Vec<_>, Vec<_>) = dropped.partition(|path| *path == SKILL_FILE);
    for path in others.into_iter().chain(skill_file) {
        remove_file(folder, path)?;
    }
    Ok(())
}

fn check_destinations(
    folder: &Path,
    held: &Files,
    files: &Files,
) -> Result<BTreeMap<String, FolderRemoval>> {
    ensure_no_link(folder)?;
    let mut replacements = BTreeMap::new();
    if held.is_empty() && is_non_empty_dir(folder)? {
        bail!(
            "{} holds files but no SKILL.md Shoal read; move it aside first",
            folder.display()
        );
    }
    for path in files.keys() {
        let target = folder.join(path);
        check_parents(folder, &target, held)?;
        match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.is_dir() => {
                let mut plan = FolderRemoval::default();
                plan.inspect(folder, &target, held, files)?;
                replacements.insert(path.clone(), plan);
            }
            Ok(metadata) if !metadata.is_file() || !held.contains_key(path) => bail!(
                "{} holds something the diff did not show; move it aside first",
                target.display()
            ),
            _ => {}
        }
    }
    Ok(replacements)
}

fn check_parents(folder: &Path, target: &Path, held: &Files) -> Result<()> {
    let parents = (target.ancestors().skip(1)).take_while(|parent| *parent != folder);
    for parent in parents {
        let shown = (parent.strip_prefix(folder).ok())
            .and_then(Path::to_str)
            .is_some_and(|relative| held.contains_key(relative));
        if !shown {
            ensure_no_link(parent)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct FolderRemoval {
    files: Vec<PathBuf>,
    directories: Vec<PathBuf>,
}

impl FolderRemoval {
    fn inspect(&mut self, folder: &Path, target: &Path, held: &Files, files: &Files) -> Result<()> {
        for entry in fs::read_dir(target).with_context(|| format!("read {}", target.display()))? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                self.inspect(folder, &path, held, files)?;
            } else if kind.is_file()
                && path
                    .strip_prefix(folder)?
                    .to_str()
                    .is_some_and(|name| held.contains_key(name) && !files.contains_key(name))
            {
                self.files.push(path);
            } else {
                bail!(
                    "{} holds something the diff did not show; move it aside first",
                    path.display()
                );
            }
        }
        self.directories.push(target.to_owned());
        Ok(())
    }

    fn remove(&self) -> Result<()> {
        for path in &self.files {
            fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
        }
        for path in &self.directories {
            fs::remove_dir(path).with_context(|| format!("remove {}", path.display()))?;
        }
        Ok(())
    }
}

fn is_non_empty_dir(path: &Path) -> Result<bool> {
    match fs::read_dir(path) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

fn remove_file(folder: &Path, path: &str) -> Result<()> {
    let target = folder.join(path);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.is_file() => {
            fs::remove_file(&target).with_context(|| format!("remove {}", target.display()))?
        }
        _ => return Ok(()),
    }
    let emptied = target
        .ancestors()
        .skip(1)
        .take_while(|parent| parent.starts_with(folder));
    for parent in emptied {
        match fs::remove_dir(parent) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
                ) =>
            {
                break;
            }
            removed => removed.with_context(|| format!("remove {}", parent.display()))?,
        }
    }
    Ok(())
}

fn write_file(folder: &Path, path: &str, file: &File, held: &Files) -> Result<()> {
    let target = folder.join(path);
    let parents: Vec<&Path> = (target.ancestors().skip(1))
        .take_while(|parent| parent.starts_with(folder))
        .collect();
    for parent in parents.into_iter().rev() {
        let shown = (parent.strip_prefix(folder).ok())
            .and_then(Path::to_str)
            .is_some_and(|relative| held.contains_key(relative));
        if shown && fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_file()) {
            fs::remove_file(parent).with_context(|| format!("remove {}", parent.display()))?;
        }
        ensure_no_link(parent)?;
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let mode = if file.executable { 0o755 } else { 0o644 };
    atomic::replace_atomically(
        &target,
        &file.contents,
        ReplaceOptions {
            permissions: Permissions::Mode(mode),
            sync: false,
        },
    )
    .with_context(|| format!("write {}", target.display()))
}

fn ensure_no_link(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_dir() => {
            bail!("{} is no folder; move it aside first", path.display())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
