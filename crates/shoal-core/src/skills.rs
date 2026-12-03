//! The skills built into Shoal, and the skill directories of the AI tools on
//! this machine that receive them.
use std::{collections::BTreeMap, ffi::OsString, path::Path};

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
/// `settings`, for a launch whose environment is `environment`.
pub fn directories(
    settings: &Effective,
    environment: &BTreeMap<String, OsString>,
    home: &Path,
) -> Result<BTreeMap<String, SkillDirectory>> {
    let mut directories = BTreeMap::new();
    for name in settings.tools.keys() {
        let agent = Agent::unchecked(name.clone());
        if let Some(directory) = launch_directory(settings, &agent, environment, home)? {
            directories.insert(name.clone(), directory);
        }
    }
    Ok(directories)
}

/// The skill directory of `agent`'s AI tool for a launch whose environment
/// is `environment`, before the tool's own variables; `None` when
/// the tool receives no skills under `settings`. A tool receives them when
/// it runs as an agent or the machine gives it a `skill_dir`, unless its
/// `[agents]` entry turns it off.
pub fn launch_directory(
    settings: &Effective,
    agent: &Agent,
    environment: &BTreeMap<String, OsString>,
    home: &Path,
) -> Result<Option<SkillDirectory>> {
    let tool = settings.tools.get(agent.name());
    let Some(tool) = tool.filter(|tool| tool.receives_skills() && !settings.turned_off(agent))
    else {
        return Ok(None);
    };
    tool.skill_dir(environment, home)
}

#[cfg(test)]
mod tests;
