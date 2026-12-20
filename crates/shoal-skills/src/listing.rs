use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::{
    ai::SkillDirectory,
    config::{repo::ConfigLayers, sources::EnabledSource},
};
use shoal_protocol::skills::{
    ContentKind, InstructionsStatus, SkillListing, SkillOrigin, SkillStatus, SourceStatus,
};

use crate::{Skills, reach, record::Record, select::Selection, status::Status};

impl Skills {
    pub async fn list(&self) -> Result<SkillListing> {
        let directories = self.directories()?;
        let settings = self.config.current().resolve(&ConfigLayers::default())?;
        let files = shoal_core::instructions::files(&settings, &self.environment, &self.home)?;
        let lineages = shoal_core::instructions::lineages(&settings);
        let gathered = self.gather().await;
        let sources = self.enabled_sources().unwrap_or_default();
        let selection = gathered
            .map(|gathered| gathered.selection)
            .unwrap_or_default();
        let (clones, read) = (self.clones.clone(), sources.clone());
        let rows = tokio::task::spawn_blocking(move || {
            let skills = skill_rows(directories, &selection)?;
            let instructions =
                crate::instructions::listing::statuses(files, &read, &clones, &lineages);
            anyhow::Ok((skills, instructions))
        });
        let (skills, mut instructions) = rows.await??;
        let statuses = self.lock_statuses();
        let sources = (sources.iter())
            .map(|source| {
                let status = statuses.sources.get(&source.name);
                source_status(source, status, instructions.remove(&source.name))
            })
            .collect();
        Ok(SkillListing { sources, skills })
    }
}

fn source_status(
    source: &EnabledSource,
    status: Option<&Status>,
    instructions: Option<InstructionsStatus>,
) -> SourceStatus {
    let kinds = [
        source.skills.as_ref().map(|_| ContentKind::Skills),
        source
            .instructions
            .as_ref()
            .map(|_| ContentKind::Instructions),
    ];
    SourceStatus {
        name: source.name.clone(),
        location: source.location.to_string(),
        kinds: kinds.into_iter().flatten().collect(),
        last_fetch: status.and_then(|status| status.last_fetch),
        error: status.and_then(|status| status.error().map(str::to_owned)),
        instructions,
    }
}

fn skill_rows(
    directories: BTreeMap<String, SkillDirectory>,
    selection: &Selection,
) -> Result<Vec<SkillStatus>> {
    let mut tools_by_directory: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for (tool, directory) in directories {
        let real = reach::resolved(&directory.path)?;
        tools_by_directory.entry(real).or_default().push(tool);
    }
    let mut listed: Vec<SkillStatus> = Vec::new();
    for (directory, tools) in tools_by_directory {
        for (name, origin) in entries(&directory, selection)? {
            match (listed.iter_mut()).find(|skill| skill.name == name && skill.origin == origin) {
                Some(skill) => skill.tools.extend(tools.iter().cloned()),
                None => listed.push(SkillStatus {
                    name,
                    origin,
                    tools: tools.clone(),
                }),
            }
        }
    }
    listed.extend(selection.clashes.iter().map(|(name, clash)| SkillStatus {
        name: name.clone(),
        origin: clash.clone(),
        tools: Vec::new(),
    }));
    for skill in &mut listed {
        skill.tools.sort();
    }
    listed.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(listed)
}

fn entries(directory: &Path, selection: &Selection) -> Result<Vec<(String, SkillOrigin)>> {
    let read = match fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.with_context(|| format!("read {}", directory.display()))?,
    };
    let managed: BTreeSet<String> = Record::load(directory)?.unwrap_or_default().managed;
    let mut entries = Vec::new();
    for entry in read {
        let entry = entry.with_context(|| format!("read {}", directory.display()))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let origin = if managed.contains(&name) {
            (selection.origins.get(&name).cloned()).unwrap_or(SkillOrigin::KeptFromUnreadableSource)
        } else {
            SkillOrigin::Local
        };
        entries.push((name, origin));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests;
