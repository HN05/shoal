//! One skill directory: what a pass finds there and the changes its plan
//! makes. Shoal writes each skill as a regular copy, since Codex skips a
//! linked one.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

use anyhow::{Context, Result};
use shoal_core::fsutil::atomic::{self, Permissions, ReplaceOptions};

use crate::{
    decide::{self, Found},
    record::Record,
    skill::{File, SKILL_FILE, Skill},
};

/// Bring `directory`, a real directory, up to date with `wanted`, which
/// lists every skill to install there when `complete`; the wanted skills a
/// local skill there came to take the place of.
pub(crate) fn install<'a>(
    directory: &Path,
    wanted: &'a [Skill],
    complete: bool,
) -> Result<Vec<&'a str>> {
    let loaded = Record::load(directory)?;
    let record = loaded.clone().unwrap_or_default();
    let found = observe(directory, &record, wanted)?;
    let plan = decide::plan(&record, wanted, &found, complete);
    if loaded.as_ref() != Some(&plan.claimed) {
        plan.claimed.save(directory)?;
    }
    let written = |name: &str| plan.claimed.files.get(name).cloned().unwrap_or_default();
    for skill in &plan.install {
        write(directory, skill, &written(&skill.name))?;
    }
    for name in &plan.retire {
        retire(&directory.join(name), &written(name))?;
    }
    if plan.record != plan.claimed {
        plan.record.save(directory)?;
    }
    Ok(plan.shadowed)
}

/// Record the local skill `name` in `directory`, a real directory, as one
/// Shoal manages, once a source supplies it, so the next pass replaces it
/// with the source's copy instead of leaving it beside the source's.
pub(crate) fn adopt(directory: &Path, name: &str) -> Result<()> {
    let mut record = Record::load(directory)?.unwrap_or_default();
    let managed = record.managed.insert(name.to_owned());
    if record.shadowed.remove(name) || managed {
        record.save(directory)?;
    }
    Ok(())
}

/// What the entry of each wanted or managed skill in `directory` holds.
fn observe(directory: &Path, record: &Record, wanted: &[Skill]) -> Result<BTreeMap<String, Found>> {
    let mut entries = BTreeMap::new();
    for skill in wanted {
        let recorded = record.files.get(&skill.name).cloned().unwrap_or_default();
        let found = found(&directory.join(&skill.name), Some(skill), &recorded)?;
        entries.insert(skill.name.clone(), found);
    }
    for name in &record.managed {
        if !entries.contains_key(name) {
            let found = found(&directory.join(name), None, &BTreeSet::new())?;
            entries.insert(name.clone(), found);
        }
    }
    Ok(entries)
}

/// What the skill entry `entry` holds against `skill`, when it is wanted,
/// whose earlier copy Shoal wrote `recorded` beside its `SKILL.md`.
fn found(entry: &Path, skill: Option<&Skill>, recorded: &BTreeSet<String>) -> Result<Found> {
    let Some(metadata) = metadata(entry)? else {
        return Ok(Found::Missing);
    };
    let current = match skill {
        Some(skill) if metadata.is_dir() && skill.extra_files() == *recorded => {
            holds(entry, &skill.files)?
        }
        _ => false,
    };
    Ok(if current {
        Found::Current
    } else {
        Found::Other
    })
}

/// Whether each of `files` is a regular file under `entry`, below real
/// folders only, with its contents and mode.
fn holds(entry: &Path, files: &BTreeMap<String, File>) -> Result<bool> {
    for (path, file) in files {
        let path = entry.join(path);
        if !inside_real_folders(entry, &path)? {
            return Ok(false);
        }
        let Some(metadata) = metadata(&path)? else {
            return Ok(false);
        };
        let executable = metadata.permissions().mode() & 0o111 != 0;
        if !metadata.is_file()
            || executable != file.executable
            || metadata.len() != file.contents.len() as u64
            || fs::read(&path).with_context(|| format!("read {}", path.display()))? != file.contents
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Write `skill` as regular copies of its files, and remove those of
/// `written`, what Shoal wrote there before, that it dropped. Its entry is
/// Shoal's, so a link or a file there goes rather than lead the copy
/// elsewhere.
fn write(directory: &Path, skill: &Skill, written: &BTreeSet<String>) -> Result<()> {
    let entry = directory.join(&skill.name);
    replace_with_directory(&entry)?;
    // Dropped files go first, so a folder the skill turned into a file is
    // empty, and gone, before the file takes its place.
    let dropped = written
        .iter()
        .filter(|path| !skill.files.contains_key(*path));
    remove_files(&entry, dropped)?;
    for (path, file) in &skill.files {
        let target = entry.join(path);
        if let Some(parent) = target.parent() {
            create_directories(&entry, parent)?;
        }
        let mode = if file.executable { 0o755 } else { 0o644 };
        // Replaces a linked file itself, never the file it leads to.
        atomic::replace_atomically(
            &target,
            &file.contents,
            ReplaceOptions {
                permissions: Permissions::Mode(mode),
                sync: false,
            },
        )
        .with_context(|| format!("install skill file {}", target.display()))?;
    }
    Ok(())
}

/// Remove the managed skill at `entry`: its `SKILL.md` and the files of
/// `written`, and each folder once nothing else is left in it.
fn retire(entry: &Path, written: &BTreeSet<String>) -> Result<()> {
    let Some(found) = metadata(entry)? else {
        return Ok(());
    };
    if !found.is_dir() {
        return fs::remove_file(entry).with_context(|| format!("remove {}", entry.display()));
    }
    let skill_file = SKILL_FILE.to_owned();
    remove_files(entry, written.iter().chain([&skill_file]))?;
    remove_if_empty(entry)
}

/// Remove each file of `paths` under `entry`, and each folder between it
/// and `entry` that it leaves empty. A file below a link, or below anything
/// else that is no real folder, stays: it is not inside the entry.
fn remove_files<'a>(entry: &Path, paths: impl Iterator<Item = &'a String>) -> Result<()> {
    for path in paths {
        let file = entry.join(path);
        if !inside_real_folders(entry, &file)? {
            continue;
        }
        if metadata(&file)?.is_some_and(|metadata| !metadata.is_dir()) {
            fs::remove_file(&file).with_context(|| format!("remove {}", file.display()))?;
        }
        let folders = file
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != entry);
        for folder in folders {
            remove_if_empty(folder)?;
        }
    }
    Ok(())
}

/// Whether each folder between `entry` and `file` is a real directory, so
/// `file` lies inside `entry`.
fn inside_real_folders(entry: &Path, file: &Path) -> Result<bool> {
    let folders = file
        .ancestors()
        .skip(1)
        .take_while(|folder| *folder != entry);
    for folder in folders {
        if !metadata(folder)?.is_some_and(|metadata| metadata.is_dir()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn remove_if_empty(folder: &Path) -> Result<()> {
    match fs::remove_dir(folder) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
            ) =>
        {
            Ok(())
        }
        result => result.with_context(|| format!("remove {}", folder.display())),
    }
}

/// Make `path` a real directory, removing a link or a file in its place.
fn replace_with_directory(path: &Path) -> Result<()> {
    if metadata(path)?.is_some_and(|metadata| !metadata.is_dir()) {
        fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
    }
    fs::create_dir_all(path).with_context(|| format!("create {}", path.display()))
}

/// Create the folders from `entry` down to `folder`, each a real directory,
/// so no link inside the entry leads a write out of it.
fn create_directories(entry: &Path, folder: &Path) -> Result<()> {
    let Ok(relative) = folder.strip_prefix(entry) else {
        return Ok(());
    };
    let mut path = entry.to_owned();
    for part in relative.components() {
        path.push(part);
        replace_with_directory(&path)?;
    }
    Ok(())
}

/// `path`'s own metadata, never a link's target's; `None` when nothing is
/// there.
fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

#[cfg(test)]
mod tests;
