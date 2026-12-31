use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use super::{MODES_DIR, ModeChange, RULES_DIR, ensure_configurable};
use crate::{config::repo::RepoConfig, placeholders::refuse_renamed};

pub type Files = BTreeMap<String, PathBuf>;

enum FileError {
    Invalid(anyhow::Error),
    Duplicate(anyhow::Error),
}

/// Fill one layer's omitted inline texts from the `modes/<name>.md` and
/// `rules/<name>.md` files in `directories`, where each file may be in only
/// one of them. A file names its mode or rule, which it adds when the layer
/// has none of that name. A file an inline value overrides is never read.
pub(crate) fn fill(config: &mut RepoConfig, directories: &[PathBuf]) -> Result<Files> {
    fill_with(config, directories, &mut |path, problem| match problem {
        FileError::Invalid(error) => Err(error).with_context(|| path.display().to_string()),
        FileError::Duplicate(error) => Err(error),
    })
}

pub(crate) fn fill_recovering(
    config: &mut RepoConfig,
    directories: &[PathBuf],
    diagnostics: &mut Vec<crate::config::recovery::Diagnostic>,
) -> Result<Files> {
    fill_with(config, directories, &mut |path, problem| {
        let (FileError::Invalid(error) | FileError::Duplicate(error)) = problem;
        diagnostics.push(crate::config::recovery::Diagnostic {
            file: path.to_owned(),
            setting: Vec::new(),
            line: None,
            column: None,
            reason: format!("{error:#}"),
            source_excerpt: None,
        });
        Ok(())
    })
}

fn fill_with(
    config: &mut RepoConfig,
    directories: &[PathBuf],
    reject: &mut impl FnMut(&Path, FileError) -> Result<()>,
) -> Result<Files> {
    let mut files = Files::new();
    for (name, path) in markdown_files(directories, MODES_DIR, reject)? {
        if let Err(error) = ensure_configurable(&name.as_str().into(), ModeChange::Mode) {
            reject(&path, FileError::Invalid(error))?;
            continue;
        }
        let mode = config.modes.entry(name.clone()).or_default();
        if mode.instructions.is_none() {
            let text = read(&path)?;
            if let Err(error) = refuse_renamed("the file", &text) {
                reject(&path, FileError::Invalid(error))?;
                continue;
            }
            mode.instructions = Some(text);
            files.insert(format!("{MODES_DIR}.{name}.instructions"), path);
        }
    }
    for (name, path) in markdown_files(directories, RULES_DIR, reject)? {
        let rule = config.rules.entry(name.clone()).or_default();
        if rule.text.is_none() {
            let text = read(&path)?;
            if let Err(error) = refuse_renamed("the file", &text) {
                reject(&path, FileError::Invalid(error))?;
                continue;
            }
            rule.text = Some(text);
            files.insert(format!("{RULES_DIR}.{name}.text"), path);
        }
    }
    Ok(files)
}

pub(crate) fn template_files(directories: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for directory in directories {
        for subdirectory in [MODES_DIR, RULES_DIR] {
            files.extend(markdown_in(&directory.join(subdirectory))?);
        }
    }
    Ok(files)
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn markdown_files(
    directories: &[PathBuf],
    subdirectory: &str,
    reject: &mut impl FnMut(&Path, FileError) -> Result<()>,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut duplicated = std::collections::BTreeSet::new();
    for directory in directories
        .iter()
        .map(|directory| directory.join(subdirectory))
    {
        for path in markdown_in(&directory)? {
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if let Err(error) = crate::validate::name(subdirectory.trim_end_matches('s'), name) {
                reject(&path, FileError::Invalid(error))?;
                continue;
            }
            if duplicated.contains(name) {
                continue;
            }
            if let Some(first) = found.remove(name) {
                let reason = format!(
                    "both {} and {} exist; keep only one {subdirectory}/{name}.md",
                    first.display(),
                    path.display()
                );
                reject(
                    &first,
                    FileError::Duplicate(anyhow::anyhow!(reason.clone())),
                )?;
                reject(&path, FileError::Duplicate(anyhow::anyhow!(reason)))?;
                duplicated.insert(name.to_owned());
                continue;
            }
            found.insert(name.to_owned(), path);
        }
    }
    Ok(found)
}

fn markdown_in(directory: &Path) -> Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("read {}", directory.display()));
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry
            .with_context(|| format!("read {}", directory.display()))?
            .path();
        if path.extension().is_some_and(|extension| extension == "md") {
            files.push(path);
        }
    }
    Ok(files)
}
