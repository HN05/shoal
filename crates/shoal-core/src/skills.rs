use std::{collections::BTreeMap, ffi::OsString, path::Path};

use anyhow::Result;

use crate::{agent::Agent, ai::SkillDirectory, config::Effective};

#[derive(Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: &'static str,
    pub contents: &'static str,
}

pub const SHOAL: Skill = Skill {
    name: "shoal",
    contents: include_str!("skills/shoal.md"),
};

pub const BUILT_IN: &[Skill] = &[SHOAL];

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
