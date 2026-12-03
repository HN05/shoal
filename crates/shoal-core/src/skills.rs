//! The skills built into Shoal, and the skill directories of the AI tools on
//! this machine that receive them.
use std::{collections::BTreeMap, path::Path};

use anyhow::Result;

use crate::{agent::Agent, ai::SkillDirectory, config::Effective};

/// A skill built into Shoal's binary, so every installation carries the
/// version that runs.
#[derive(Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: &'static str,
    /// Its `SKILL.md`.
    pub contents: &'static str,
}

/// What Shoal's commands do, which `shoal skill` prints.
pub const SHOAL: Skill = Skill {
    name: "shoal",
    contents: include_str!("skills/shoal.md"),
};

pub const BUILT_IN: &[Skill] = &[SHOAL];

/// The skill directory of each AI tool that receives skills under
/// `settings`: one that runs as an agent or that the machine gives a
/// `skill_dir`, unless its `[agents]` entry turns it off.
pub fn directories(settings: &Effective, home: &Path) -> Result<BTreeMap<String, SkillDirectory>> {
    let mut directories = BTreeMap::new();
    for (name, tool) in &settings.tools {
        if !tool.receives_skills() || settings.turned_off(&Agent::unchecked(name.clone())) {
            continue;
        }
        if let Some(directory) = tool.skill_dir(home)? {
            directories.insert(name.clone(), directory);
        }
    }
    Ok(directories)
}

#[cfg(test)]
mod tests;
