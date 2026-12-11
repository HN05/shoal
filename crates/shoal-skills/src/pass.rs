//! One pass over the AI tools' skill directories, each real directory
//! once, so a directory linked to another's gets one copy.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use anyhow::{Context, Result};
use shoal_core::ai::SkillDirectory;
use shoal_daemon_base::log;

use crate::{
    reach::{self, Reach},
    skill::Skill,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Shadowed {
    pub(crate) skill: String,
    pub(crate) directory: PathBuf,
}

pub(crate) fn install(
    directories: BTreeMap<String, SkillDirectory>,
    wanted: &[Skill],
    complete: bool,
    reach: &Reach,
) -> Vec<Shadowed> {
    let mut real = BTreeSet::new();
    for (tool, directory) in directories {
        match real_directory(&directory, reach) {
            Ok(Some(path)) => {
                real.insert(path);
            }
            Ok(None) => {}
            Err(error) => log!("skills for {tool}: {error:#}"),
        }
    }
    let mut shadowed = Vec::new();
    for directory in real {
        match crate::directory::install(&directory, wanted, complete) {
            Ok(skills) => shadowed.extend(skills.into_iter().map(|skill| Shadowed {
                skill: skill.to_owned(),
                directory: directory.clone(),
            })),
            Err(error) => log!("skills in {}: {error:#}", directory.display()),
        }
    }
    shadowed
}

/// It resolves before it creates anything, so a link cannot lead the
/// writes out of `reach`.
fn real_directory(directory: &SkillDirectory, reach: &Reach) -> Result<Option<PathBuf>> {
    let in_use = directory.homes.is_empty() || directory.homes.iter().any(|home| home.is_dir());
    let real = reach::resolved(&directory.path)?;
    if !in_use || !reach.allows(&real) {
        return Ok(None);
    }
    fs::create_dir_all(&real).with_context(|| format!("create {}", real.display()))?;
    Ok(Some(real))
}

#[cfg(test)]
mod tests;
