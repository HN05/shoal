//! One pass over the AI tools' instruction files, each real file once, so
//! tools whose files are linked together get one section per source.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use shoal_core::{
    ai::InstructionsFile,
    fsutil::{
        self,
        atomic::{Permissions, ReplaceOptions},
    },
};
use shoal_daemon_base::log;

use super::{
    assemble::Wanted,
    section::{self, Document},
    supply::Supplied,
};
use crate::reach::{self, Reach};

/// The tools of each real instruction file Shoal may write.
pub(crate) type Shared = BTreeMap<PathBuf, Vec<String>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// Files whose tools want different text of a source, which therefore
    /// hold only its `all.md`.
    pub(crate) conflicts: Vec<Conflict>,
    /// Files Shoal could not read or write.
    pub(crate) failures: Vec<(PathBuf, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Conflict {
    pub(crate) file: PathBuf,
    pub(crate) source: String,
    pub(crate) tools: Vec<String>,
}

/// With `launched`, writes only the file that tool reads.
pub(crate) fn write(
    files: BTreeMap<String, InstructionsFile>,
    supplied: &[Supplied],
    reach: &Reach,
    launched: Option<&str>,
) -> Outcome {
    let mut outcome = Outcome::default();
    let mut shared = shared(files, reach);
    if let Some(launched) = launched {
        shared.retain(|_, tools| tools.iter().any(|tool| tool == launched));
    }
    for (file, tools) in shared {
        let wanted = wanted(&file, &tools, supplied, &mut outcome.conflicts);
        if let Err(error) = write_file(&file, &wanted) {
            outcome.failures.push((file, format!("{error:#}")));
        }
    }
    outcome
}

/// Leaves out a file whose tool is not in use, and one outside `reach`.
pub(crate) fn shared(files: BTreeMap<String, InstructionsFile>, reach: &Reach) -> Shared {
    let mut shared = Shared::new();
    for (tool, file) in files {
        let in_use = file.homes.is_empty() || file.homes.iter().any(|home| home.is_dir());
        if !in_use {
            continue;
        }
        match reach::resolved(&file.path) {
            Ok(real) if reach.allows(&real) => shared.entry(real).or_default().push(tool),
            Ok(_) => {}
            Err(error) => log!("instructions for {tool}: {error:#}"),
        }
    }
    shared
}

/// Each source's section for a file `tools` share.
fn wanted<'a>(
    file: &Path,
    tools: &[String],
    supplied: &'a [Supplied],
    conflicts: &mut Vec<Conflict>,
) -> BTreeMap<&'a str, (&'a str, Wanted)> {
    let mut wanted = BTreeMap::new();
    for source in supplied {
        let section = match &source.assembly {
            None => Wanted::Kept,
            Some(assembly) => {
                let texts: Vec<&Wanted> = (tools.iter())
                    .filter_map(|tool| assembly.tools.get(tool))
                    .collect();
                match texts.split_first() {
                    None => Wanted::Nothing,
                    Some((first, rest)) if rest.iter().all(|text| text == first) => {
                        (*first).clone()
                    }
                    Some(_) => {
                        conflicts.push(Conflict {
                            file: file.to_owned(),
                            source: source.source.clone(),
                            tools: tools.to_vec(),
                        });
                        assembly.every_tool.clone()
                    }
                }
            }
        };
        wanted.insert(source.source.as_str(), (source.location.as_str(), section));
    }
    wanted
}

/// Removes the section of each source that `wanted` lacks, since that
/// source left the config or gives no instructions now.
pub(crate) fn update(document: &Document, wanted: &BTreeMap<&str, (&str, Wanted)>) -> Document {
    let mut sections = document.sections.clone();
    sections.retain(|source, _| wanted.contains_key(source.as_str()));
    for (source, (location, wanted_section)) in wanted {
        match wanted_section {
            Wanted::Text(text) => {
                let written = section::section(source, location, text);
                sections.insert((*source).to_owned(), written);
            }
            Wanted::Nothing => {
                sections.remove(*source);
            }
            Wanted::Kept => {}
        }
    }
    Document {
        sections,
        user: document.user.clone(),
    }
}

fn write_file(file: &Path, wanted: &BTreeMap<&str, (&str, Wanted)>) -> Result<()> {
    let existing =
        fsutil::read_optional(file).with_context(|| format!("read {}", file.display()))?;
    let document = section::parse(existing.as_deref().unwrap_or_default()).with_context(|| {
        format!(
            "read Shoal's sections in {}; fix or remove its shoal markers",
            file.display()
        )
    })?;
    let updated = update(&document, wanted);
    if updated == document || (existing.is_none() && updated.sections.is_empty()) {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let permissions = match existing {
        Some(_) => Permissions::Preserve,
        None => Permissions::Mode(0o644),
    };
    fsutil::atomic::replace_atomically(
        file,
        section::render(&updated).as_bytes(),
        ReplaceOptions {
            permissions,
            sync: false,
        },
    )
    .with_context(|| format!("write {}", file.display()))
}

#[cfg(test)]
mod tests;
