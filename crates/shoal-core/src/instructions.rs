//! Which file each AI tool reads the user's own instructions from, which
//! the daemon writes the sources' instructions into.
use std::{collections::BTreeMap, ffi::OsString, path::Path};

use anyhow::Result;

use crate::{agent::Agent, ai::InstructionsFile, config::Effective};

/// The name of a source's instruction file that every tool receives.
pub const EVERY_TOOL: &str = "all";

pub fn files(
    settings: &Effective,
    environment: &BTreeMap<String, OsString>,
    home: &Path,
) -> Result<BTreeMap<String, InstructionsFile>> {
    let mut files = BTreeMap::new();
    for name in settings.tools.keys() {
        let agent = Agent::unchecked(name.clone());
        if let Some(file) = launch_file(settings, &agent, environment, home)? {
            files.insert(name.clone(), file);
        }
    }
    Ok(files)
}

pub fn launch_file(
    settings: &Effective,
    agent: &Agent,
    environment: &BTreeMap<String, OsString>,
    home: &Path,
) -> Result<Option<InstructionsFile>> {
    let tool = settings.tools.get(agent.name());
    let Some(tool) =
        tool.filter(|tool| tool.receives_instructions() && !settings.turned_off(agent))
    else {
        return Ok(None);
    };
    tool.instructions_file(environment, home)
}

/// Each tool configured on the machine, with the names its instructions
/// come from, nearest first: its own, then each base's.
pub fn lineages(settings: &Effective) -> BTreeMap<String, Vec<String>> {
    (settings.tools.iter())
        .map(|(name, tool)| (name.clone(), tool.lineage().to_vec()))
        .collect()
}

#[cfg(test)]
mod tests;
