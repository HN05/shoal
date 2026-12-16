use crate::config::hooks::HookCommand;
use crate::config::modes;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use super::RepoConfig;

/// The repository-owned configuration layers before they are resolved. Keeping
/// them separate lets callers explain where an effective value came from.
#[derive(Debug, Default, Clone, Deserialize, Serialize)]
pub struct ConfigLayers {
    #[serde(default)]
    pub diagnostics: Vec<crate::config::recovery::Diagnostic>,
    #[serde(default)]
    pub worktree_path: Option<PathBuf>,
    #[serde(default)]
    pub local_path: Option<PathBuf>,
    pub shared_repository: RepoConfig,
    pub shared_path: Option<PathBuf>,
    pub worktree_file: RepoConfig,
    /// The file in the repository's own directory, outside every Git tree.
    pub local_config: RepoConfig,
    #[serde(default)]
    pub worktree_template_files: modes::Files,
    #[serde(default)]
    pub local_template_files: modes::Files,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected_worktree_file: Option<String>,
    /// The secrets the repository's webhook triggers sign with that these
    /// layers may not name, such as those of its checkout's file, which a
    /// workspace's own file can lack; no agent receives them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub signing_secrets: BTreeSet<String>,
}

pub fn parse(text: &str) -> Result<RepoConfig> {
    let config = crate::config::parse::repository(text)?;
    config.validate()?;
    Ok(config)
}

pub const LOCAL_DIR: &str = ".shoal";

pub fn shared_config_path(repository_dir: &Path) -> PathBuf {
    repository_dir.join(LOCAL_DIR).join("shared.toml")
}

pub fn local_config_path(repository_dir: &Path) -> PathBuf {
    repository_dir.join(LOCAL_DIR).join("config.toml")
}

/// The local config of the repository whose directory is `repository_dir`,
/// read in place, with the mode and rule files beside it and the files
/// they came from.
/// Relative hook paths and `setup.command` name scripts in its directory, so
/// they become absolute.
pub fn load_local(repository_dir: &Path) -> Result<(RepoConfig, modes::Files)> {
    let path = local_config_path(repository_dir);
    let directory = repository_dir.join(LOCAL_DIR);
    let text =
        crate::fsutil::read_optional(&path).with_context(|| format!("read {}", path.display()))?;
    let mut config = match text {
        Some(text) => parse(&text).with_context(|| format!("parse {}", path.display()))?,
        None => RepoConfig::default(),
    };
    resolve_script_paths(&mut config, &directory);
    let files = modes::fill(&mut config, &[directory])?;
    Ok((config, files))
}

pub(super) fn resolve_script_paths(config: &mut RepoConfig, directory: &Path) {
    for &kind in crate::config::hooks::HookKind::ALL {
        if let Some(command) = kind.repository_command_mut(config) {
            *command = directory.join(&*command).to_string_lossy().into_owned();
        }
    }
}

/// The error of a worktree's config that the current format rejects, as
/// opposed to one that could not be read. Its message names the file.
#[derive(Debug)]
pub struct Rejected(String);

impl Rejected {
    pub fn is(error: &anyhow::Error) -> bool {
        error.downcast_ref::<Self>().is_some()
    }
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Rejected {}

/// The names a worktree's config file may have, the default first.
const WORKTREE_FILES: [&str; 2] = [".shoal.toml", ".shoal/config.toml"];

/// The config file of the worktree at `workspace_dir`: the one of its names
/// that exists, else the default name.
pub fn worktree_config_path(workspace_dir: &Path) -> PathBuf {
    let paths = WORKTREE_FILES.map(|name| workspace_dir.join(name));
    let found = paths.iter().find(|path| path.exists()).cloned();
    found.unwrap_or_else(|| workspace_dir.join(WORKTREE_FILES[0]))
}

pub fn load(workspace_dir: &Path) -> Result<(RepoConfig, modes::Files)> {
    let paths = WORKTREE_FILES.map(|name| workspace_dir.join(name));
    let found: Vec<_> = paths.iter().filter(|p| p.exists()).collect();
    if found.len() > 1 {
        return Err(Rejected(
            "both .shoal.toml and .shoal/config.toml exist; keep only one repository config".into(),
        )
        .into());
    }
    let mut config = match found.first() {
        Some(path) => {
            let text =
                fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
            parse(&text).with_context(|| Rejected(format!("parse {}", path.display())))?
        }
        None => RepoConfig::default(),
    };
    let files = modes::fill(
        &mut config,
        &[workspace_dir.to_owned(), workspace_dir.join(".shoal")],
    )?;
    Ok((config, files))
}

/// Read usable settings without changing a rejected value on disk.
pub fn read_shared(
    path: &Path,
) -> Result<(
    RepoConfig,
    Vec<crate::config::recovery::Diagnostic>,
    crate::config::signing_secrets::Exclusions,
)> {
    let (mut config, diagnostics, exclusions) = read_file(path)?;
    if let Some(directory) = path.parent() {
        resolve_script_paths(&mut config, directory);
    }
    Ok((config, diagnostics, exclusions))
}

fn read_file(
    path: &Path,
) -> Result<(
    RepoConfig,
    Vec<crate::config::recovery::Diagnostic>,
    crate::config::signing_secrets::Exclusions,
)> {
    let mut diagnostics = Vec::new();
    let mut sources = [crate::config::recovery::Source::read(
        path.to_owned(),
        &mut diagnostics,
    )?];
    let signing_secrets = sources[0].signing_secrets.clone();
    let config = crate::config::recovery::recover(&mut sources, &mut diagnostics, |sources| {
        sources[0].parse(parse)
    })?;
    Ok((config, diagnostics, signing_secrets))
}

pub fn read_local(
    repository_dir: &Path,
) -> Result<(
    RepoConfig,
    modes::Files,
    Vec<crate::config::recovery::Diagnostic>,
    crate::config::signing_secrets::Exclusions,
)> {
    let (mut config, mut diagnostics, signing_secrets) =
        read_file(&local_config_path(repository_dir))?;
    let directory = repository_dir.join(LOCAL_DIR);
    resolve_script_paths(&mut config, &directory);
    let files = modes::fill_recovering(&mut config, &[directory], &mut diagnostics)?;
    Ok((config, files, diagnostics, signing_secrets))
}

pub fn read(
    workspace_dir: &Path,
) -> Result<(
    RepoConfig,
    modes::Files,
    Vec<crate::config::recovery::Diagnostic>,
    crate::config::signing_secrets::Exclusions,
)> {
    if WORKTREE_FILES
        .iter()
        .filter(|name| workspace_dir.join(name).exists())
        .count()
        > 1
    {
        return Err(Rejected(
            "both .shoal.toml and .shoal/config.toml exist; keep only one repository config".into(),
        )
        .into());
    }
    let path = worktree_config_path(workspace_dir);
    let (mut config, mut diagnostics, signing_secrets) = read_file(&path)?;
    let files = modes::fill_recovering(
        &mut config,
        &[workspace_dir.to_owned(), workspace_dir.join(".shoal")],
        &mut diagnostics,
    )?;
    Ok((config, files, diagnostics, signing_secrets))
}
