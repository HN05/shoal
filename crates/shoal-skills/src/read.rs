//! Reading the skills a source supplies from its files: each
//! `<skills path>/*/SKILL.md` is one skill, named by its folder.
use std::{collections::BTreeMap, fs, io, os::unix::fs::PermissionsExt as _, path::Path};

use anyhow::{Context, Result};
use shoal_core::config::sources::SkillsKind;

use crate::skill::{File, SKILL_FILE, Skill, check_file_path};

/// The skills of `kind` under `root`, the source's files, by name; a
/// folder whose name is no valid skill name is left out and logged.
pub(crate) fn skills(root: &Path, kind: &SkillsKind) -> Result<Vec<Skill>> {
    let folder = root.join(&kind.path);
    let entries = fs::read_dir(&folder).with_context(|| format!("read {}", folder.display()))?;
    let mut skills = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", folder.display()))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let path = entry.path();
        if name.starts_with('.') || !is_skill(&path)? {
            continue;
        }
        if kind.only.as_ref().is_some_and(|only| !only.contains(&name)) {
            continue;
        }
        if let Err(error) = shoal_protocol::validate::name("skill", &name) {
            shoal_daemon_base::log!("skills in {}: {error:#}", path.display());
            continue;
        }
        let files = files(&path).with_context(|| format!("read skill {}", path.display()))?;
        skills.push(Skill { name, files });
    }
    skills.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(skills)
}

/// Whether `path` is a real folder that holds a `SKILL.md` file.
fn is_skill(path: &Path) -> Result<bool> {
    let real_folder = metadata(path)?.is_some_and(|metadata| metadata.is_dir());
    Ok(real_folder && metadata(&path.join(SKILL_FILE))?.is_some_and(|file| file.is_file()))
}

/// The regular files under `folder`, by `/`-separated path. Links and
/// names that start with a dot stay out: a copy is regular files, and a
/// link could lead outside the source. So does a path the record would
/// refuse, logged, since a record it cannot read stops every later pass.
pub(crate) fn files(folder: &Path) -> Result<BTreeMap<String, File>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![(folder.to_owned(), String::new())];
    while let Some((directory, prefix)) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let relative = format!("{prefix}{name}");
            if let Err(error) = check_file_path(&relative) {
                shoal_daemon_base::log!("skills in {}: {error:#}", folder.display());
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                let path = entry.path();
                let executable = entry.metadata()?.permissions().mode() & 0o111 != 0;
                let contents =
                    fs::read(&path).with_context(|| format!("read {}", path.display()))?;
                files.insert(
                    relative,
                    File {
                        contents,
                        executable,
                    },
                );
            }
        }
    }
    Ok(files)
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

#[cfg(test)]
mod tests;
