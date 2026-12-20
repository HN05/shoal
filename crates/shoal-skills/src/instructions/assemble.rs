//! What a source's instruction files give each tool, with every include
//! expanded.
use std::collections::{BTreeMap, BTreeSet};

use shoal_core::instructions::EVERY_TOOL;

/// A source's instruction files, by name without `.md`.
pub(crate) type Files = BTreeMap<String, String>;

/// What a tool's file should hold of one source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Wanted {
    Text(String),
    /// No file applies, or the files that apply are empty.
    #[default]
    Nothing,
    /// The text could not be made, so the section stays as last written.
    Kept,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Assembly {
    pub(crate) tools: BTreeMap<String, Wanted>,
    /// `all.md` alone, for a file that tools with different texts share.
    pub(crate) every_tool: Wanted,
    /// Each include cycle, as the files it runs through.
    pub(crate) cycles: BTreeSet<Vec<String>>,
    /// Files that match no tool, and that no file in use includes.
    pub(crate) unused: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Cycle(Vec<String>);

/// `lineages` gives each tool configured on the machine with its bases,
/// nearest first.
pub(crate) fn assemble(files: &Files, lineages: &BTreeMap<String, Vec<String>>) -> Assembly {
    let mut assembly = Assembly::default();
    let every_tool = expanded(files, EVERY_TOOL);
    assembly.every_tool = wanted(&[&every_tool], &mut assembly.cycles);
    for (tool, lineage) in lineages {
        let nearest = lineage.iter().find(|name| files.contains_key(*name));
        let own = nearest.map(|name| expanded(files, name));
        let parts: Vec<&Result<Option<String>, Cycle>> = [Some(&every_tool), own.as_ref()]
            .into_iter()
            .flatten()
            .collect();
        let tool_wanted = wanted(&parts, &mut assembly.cycles);
        assembly.tools.insert(tool.clone(), tool_wanted);
    }
    assembly.unused = unused(files, lineages);
    assembly
}

fn wanted(parts: &[&Result<Option<String>, Cycle>], cycles: &mut BTreeSet<Vec<String>>) -> Wanted {
    let mut texts = Vec::new();
    let mut kept = false;
    for part in parts {
        match part {
            Ok(text) => texts.extend(text.as_deref()),
            Err(Cycle(files)) => {
                cycles.insert(files.clone());
                kept = true;
            }
        }
    }
    if kept {
        return Wanted::Kept;
    }
    let text: Vec<&str> = (texts.iter())
        .map(|text| text.trim_matches('\n'))
        .filter(|text| !text.trim().is_empty())
        .collect();
    if text.is_empty() {
        Wanted::Nothing
    } else {
        Wanted::Text(text.join("\n\n"))
    }
}

/// `Ok(None)` for a file the source lacks.
fn expanded(files: &Files, name: &str) -> Result<Option<String>, Cycle> {
    if !files.contains_key(name) {
        return Ok(None);
    }
    expand(files, name, &mut Vec::new()).map(Some)
}

fn expand(files: &Files, name: &str, including: &mut Vec<String>) -> Result<String, Cycle> {
    if let Some(start) = including.iter().position(|file| file == name) {
        let mut cycle = including[start..].to_vec();
        cycle.push(name.to_owned());
        return Err(Cycle(cycle));
    }
    including.push(name.to_owned());
    let mut text = String::new();
    for line in files[name].split_inclusive('\n') {
        match included(files, line) {
            Some(file) => {
                let inner = expand(files, file, including)?;
                text.push_str(&inner);
                if !inner.ends_with('\n') {
                    text.push('\n');
                }
            }
            None => text.push_str(line),
        }
    }
    including.pop();
    Ok(text)
}

/// The file a line includes: one that is exactly `@<file>.md` and names a
/// file of the source. Any other `@` line stays, so the tool's own imports
/// still work.
fn included<'a>(files: &'a Files, line: &str) -> Option<&'a str> {
    let name = line
        .trim_end_matches(['\n', '\r'])
        .strip_prefix('@')?
        .strip_suffix(".md")?;
    files.get_key_value(name).map(|(name, _)| name.as_str())
}

fn unused(files: &Files, lineages: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut used = BTreeSet::new();
    let mut pending: Vec<&str> = (files.keys())
        .map(String::as_str)
        .filter(|name| *name == EVERY_TOOL || lineages.contains_key(*name))
        .collect();
    while let Some(name) = pending.pop() {
        if !used.insert(name) {
            continue;
        }
        for line in files[name].lines() {
            pending.extend(included(files, line));
        }
    }
    (files.keys())
        .filter(|name| !used.contains(name.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
