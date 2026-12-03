//! One skill directory: what a pass finds there and the changes its plan
//! makes. Shoal writes each skill as a regular copy, since Codex skips a
//! linked one.
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::{
    fsutil::atomic::{self, Permissions, ReplaceOptions},
    skills::Skill,
};

use crate::{
    decide::{self, Found},
    record::Record,
};

/// Bring `directory`, a real directory, up to date with `built_in`; the
/// built-in skills a local skill there came to take the place of.
pub(crate) fn install<'a>(directory: &Path, built_in: &'a [Skill]) -> Result<Vec<&'a str>> {
    let loaded = Record::load(directory)?;
    let record = loaded.clone().unwrap_or_default();
    let found = observe(directory, &record, built_in)?;
    let plan = decide::plan(&record, built_in, &found);
    if loaded.as_ref() != Some(&plan.claimed) {
        plan.claimed.save(directory)?;
    }
    for skill in &plan.install {
        write(directory, skill)?;
    }
    for name in &plan.retire {
        retire(&directory.join(name))?;
    }
    if plan.record != plan.claimed {
        plan.record.save(directory)?;
    }
    Ok(plan.shadowed)
}

/// What the entry of each built-in or managed skill in `directory` holds.
fn observe(
    directory: &Path,
    record: &Record,
    built_in: &[Skill],
) -> Result<BTreeMap<String, Found>> {
    let built = built_in
        .iter()
        .map(|skill| (skill.name, Some(skill.contents)));
    let managed = (record.managed.iter())
        .filter(|name| !built_in.iter().any(|skill| skill.name == *name))
        .map(|name| (name.as_str(), None));
    built
        .chain(managed)
        .map(|(name, contents)| Ok((name.to_owned(), found(&directory.join(name), contents)?)))
        .collect()
}

/// What the skill entry `entry` holds against `contents`, the built-in
/// skill's `SKILL.md`, if Shoal builds it in.
fn found(entry: &Path, contents: Option<&str>) -> Result<Found> {
    let Some(found) = metadata(entry)? else {
        return Ok(Found::Missing);
    };
    let file = skill_file(entry);
    let current = match contents {
        Some(contents) if found.is_dir() => {
            metadata(&file)?.is_some_and(|metadata| metadata.is_file())
                && fs::read(&file).with_context(|| format!("read {}", file.display()))?
                    == contents.as_bytes()
        }
        _ => false,
    };
    Ok(if current {
        Found::Current
    } else {
        Found::Other
    })
}

/// Write `skill` as a regular copy. Its entry is Shoal's, so a link or a
/// file there goes rather than lead the copy elsewhere.
fn write(directory: &Path, skill: &Skill) -> Result<()> {
    let entry = directory.join(skill.name);
    if metadata(&entry)?.is_some_and(|metadata| !metadata.is_dir()) {
        fs::remove_file(&entry).with_context(|| format!("remove {}", entry.display()))?;
    }
    fs::create_dir_all(&entry).with_context(|| format!("create {}", entry.display()))?;
    let file = skill_file(&entry);
    // Replaces a linked `SKILL.md` itself, never the file it leads to.
    atomic::replace_atomically(
        &file,
        skill.contents.as_bytes(),
        ReplaceOptions {
            permissions: Permissions::Mode(0o644),
            sync: false,
        },
    )
    .with_context(|| format!("install skill at {}", file.display()))
}

/// Remove the managed skill at `entry`: its `SKILL.md`, and the directory
/// once nothing else is left in it.
fn retire(entry: &Path) -> Result<()> {
    let Some(found) = metadata(entry)? else {
        return Ok(());
    };
    if !found.is_dir() {
        return fs::remove_file(entry).with_context(|| format!("remove {}", entry.display()));
    }
    let file = skill_file(entry);
    if metadata(&file)?.is_some_and(|metadata| !metadata.is_dir()) {
        fs::remove_file(&file).with_context(|| format!("remove {}", file.display()))?;
    }
    match fs::remove_dir(entry) {
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        result => result.with_context(|| format!("remove {}", entry.display())),
    }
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

fn skill_file(entry: &Path) -> PathBuf {
    entry.join("SKILL.md")
}

#[cfg(test)]
mod tests;
