//! What `shoal skill ls` lists: each enabled source with its state, each
//! entry of the AI tools' skill directories with its origin, and the names a
//! clash keeps out of them.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::{
    ai::SkillDirectory,
    config::sources::{EnabledSource, Location},
};
use shoal_protocol::skills::{ContentKind, SkillListing, SkillOrigin, SkillStatus, SourceStatus};

use crate::{Skills, reach, record::Record, select::Selection, status::Status};

impl Skills {
    /// This machine's sources and the skills in its tools' directories,
    /// for `shoal skill ls`.
    pub async fn list(&self) -> Result<SkillListing> {
        let directories = self.directories()?;
        let gathered = self.gather().await;
        let sources = self.enabled_sources().unwrap_or_default();
        let selection = gathered
            .map(|gathered| gathered.selection)
            .unwrap_or_default();
        let skills = tokio::task::spawn_blocking(move || skill_rows(directories, &selection));
        let skills = skills.await??;
        let statuses = self.lock_statuses();
        let sources = (sources.iter())
            .map(|source| source_status(source, statuses.sources.get(&source.name)))
            .collect();
        Ok(SkillListing { sources, skills })
    }
}

fn source_status(source: &EnabledSource, status: Option<&Status>) -> SourceStatus {
    SourceStatus {
        name: source.name.clone(),
        location: match &source.location {
            Location::Git { url, .. } => url.clone(),
            Location::Directory(path) => path.display().to_string(),
        },
        kinds: source.skills.iter().map(|_| ContentKind::Skills).collect(),
        last_fetch: status.and_then(|status| status.last_fetch),
        error: status.and_then(|status| status.error().map(str::to_owned)),
    }
}

/// The skills in `directories`, each tool's, whose origins `selection`
/// gives, followed by its clashes.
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

/// Each skill entry of `directory` with its origin: a managed one's from
/// `selection`, every other one local.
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
