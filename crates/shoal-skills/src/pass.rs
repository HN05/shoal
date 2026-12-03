//! One pass over the AI tools' skill directories, each real directory
//! once, so a directory linked to another's gets one copy.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use anyhow::{Context, Result};
use shoal_core::{ai::SkillDirectory, skills::BUILT_IN};
use shoal_daemon_base::log;

/// A built-in skill that a local skill came to take the place of.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Shadowed {
    pub(crate) skill: &'static str,
    pub(crate) directory: PathBuf,
}

/// Install the built-in skills in each tool's directory of `directories`;
/// the skills local ones came to shadow. A directory that fails is logged,
/// and the others go on.
pub(crate) fn install(directories: BTreeMap<String, SkillDirectory>) -> Vec<Shadowed> {
    let mut real = BTreeSet::new();
    for (tool, directory) in directories {
        match real_directory(&directory) {
            Ok(Some(path)) => {
                real.insert(path);
            }
            Ok(None) => {}
            Err(error) => log!("skills for {tool}: {error:#}"),
        }
    }
    let mut shadowed = Vec::new();
    for directory in real {
        match crate::directory::install(&directory, BUILT_IN) {
            Ok(skills) => shadowed.extend(skills.into_iter().map(|skill| Shadowed {
                skill,
                directory: directory.clone(),
            })),
            Err(error) => log!("skills in {}: {error:#}", directory.display()),
        }
    }
    shadowed
}

/// The real path of `directory`, created when the tool is in use here;
/// `None` when it is not.
fn real_directory(directory: &SkillDirectory) -> Result<Option<PathBuf>> {
    let in_use = directory.homes.is_empty() || directory.homes.iter().any(|home| home.is_dir());
    if !in_use {
        return Ok(None);
    }
    let path = &directory.path;
    fs::create_dir_all(path).with_context(|| format!("create {}", path.display()))?;
    let real = fs::canonicalize(path).with_context(|| format!("resolve {}", path.display()))?;
    Ok(Some(real))
}

#[cfg(test)]
mod tests;
