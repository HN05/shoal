//! Best-effort trust entries in the config files of the tools Shoal launches.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use serde_json::json;

use super::{ADDED, AgentEnvironment, integration};
use crate::{
    ai::IntegrationKind,
    env,
    fsutil::atomic::{self, Permissions, ReplaceOptions},
    model::Repository,
};
use shoal_protocol::transcripts::Environments;

/// A tool's config file that records the directories it trusts, so a
/// launch never stops at the tool's trust dialog. Updates are best effort and
/// only warn.
pub struct TrustFile {
    /// The tool's name in warnings.
    tool: &'static str,
    /// The config file the tool reads when it runs with the environment.
    config: fn(&AgentEnvironment) -> Result<std::path::PathBuf>,
    add: fn(&std::path::Path, &std::path::Path) -> Result<bool>,
    remove: fn(&std::path::Path, &[std::path::PathBuf]) -> Result<bool>,
    /// Whether the tool asks whether to trust each other working directory
    /// a launch gives it.
    asks_about_added_dirs: bool,
}

pub static CLAUDE_CODE: TrustFile = TrustFile {
    tool: "Claude Code",
    config: claude_config,
    add: trust_claude_workspace,
    remove: remove_claude_trust,
    asks_about_added_dirs: true,
};

pub static CODEX: TrustFile = TrustFile {
    tool: "Codex",
    config: codex_config,
    add: trust_codex_workspace,
    remove: remove_codex_trust,
    asks_about_added_dirs: false,
};

impl TrustFile {
    pub fn tool(&self) -> &'static str {
        self.tool
    }

    /// The directories a launch in `directory` of `repository` trusts for
    /// the tool, as [`launch_trust_paths`] gives them, with `added`, the
    /// other working directories it gives the agent, where the tool asks
    /// about them.
    pub fn launch_paths(
        &self,
        repository: Option<&Repository>,
        directory: &Path,
        added: &[PathBuf],
    ) -> Vec<PathBuf> {
        let added = if self.asks_about_added_dirs {
            added
        } else {
            &[]
        };
        launch_trust_paths(repository, directory, added)
    }

    /// Trust `paths` in the config file the tool reads when it runs with
    /// `environment`; each failure comes back as a warning.
    pub fn trust(
        &self,
        environment: &AgentEnvironment,
        paths: &[std::path::PathBuf],
    ) -> Vec<String> {
        let config = match (self.config)(environment) {
            Ok(config) => config,
            Err(error) => {
                return vec![format!(
                    "could not mark directories as trusted for {}: {error:#}",
                    self.tool
                )];
            }
        };
        paths
            .iter()
            .filter_map(|path| {
                (self.add)(&config, path).err().map(|error| {
                    format!(
                        "could not mark {} as trusted for {}: {error:#}",
                        path.display(),
                        self.tool
                    )
                })
            })
            .collect()
    }

    /// Remove the entries for `paths` from the config file of each of
    /// `environments`, while preserving other project settings.
    fn forget(
        &self,
        environments: &[AgentEnvironment],
        paths: &[std::path::PathBuf],
    ) -> Vec<String> {
        let (configs, mut warnings) = self.configs(environments);
        for config in configs {
            if let Err(error) = (self.remove)(&config, paths) {
                warnings.push(format!(
                    "could not clean {} trust config {}: {error:#}",
                    self.tool,
                    config.display()
                ));
            }
        }
        warnings
    }

    /// In each config file of `environments` that trusts a path of
    /// `moves`, each a path and the one it moved to, trust the new path
    /// instead, while preserving other project settings.
    fn rebase(
        &self,
        environments: &[AgentEnvironment],
        moves: &[(PathBuf, PathBuf)],
    ) -> Vec<String> {
        let (configs, mut warnings) = self.configs(environments);
        for config in configs {
            for (from, to) in moves {
                let trusted = (self.remove)(&config, &[trust_key(from)]);
                let moved = trusted.and_then(|trusted| match trusted {
                    true => (self.add)(&config, to),
                    false => Ok(false),
                });
                if let Err(error) = moved {
                    warnings.push(format!(
                        "could not move {} trust in {} from {} to {}: {error:#}",
                        self.tool,
                        config.display(),
                        from.display(),
                        to.display()
                    ));
                }
            }
        }
        warnings
    }

    /// The distinct config files the tool reads with `environments`, and a
    /// warning for each environment that names none.
    fn configs(&self, environments: &[AgentEnvironment]) -> (Vec<std::path::PathBuf>, Vec<String>) {
        let mut configs = Vec::new();
        let mut warnings = Vec::new();
        for environment in environments {
            match (self.config)(environment) {
                Ok(config) if !configs.contains(&config) => configs.push(config),
                Ok(_) => {}
                Err(error) => warnings.push(format!(
                    "could not clean {} trust config: {error:#}",
                    self.tool
                )),
            }
        }
        (configs, warnings)
    }
}

/// Remove a deleted repository's trust entries from the configs of the
/// tools' default locations under `home` and of `agent_environments`, the
/// locations its agents ran with; each failure comes back as a warning.
pub fn forget_repository_trust(
    home: &Path,
    repository: &Repository,
    workspace_paths: &[PathBuf],
    agent_environments: &[BTreeMap<String, String>],
) -> Vec<String> {
    let paths = repository_paths(repository, workspace_paths);
    let environments = Environments::recorded(home, agent_environments);
    let environments = environments.each();
    trust_files()
        .into_iter()
        .flat_map(|trust| trust.forget(&environments, &paths))
        .collect()
}

/// Carry a moved repository's trust entries to its new paths: `moves`
/// pairs each path it had with the one it has now, in the configs
/// [`forget_repository_trust`] cleans; each failure comes back as a
/// warning.
pub fn move_repository_trust(
    home: &Path,
    moves: &[(PathBuf, PathBuf)],
    agent_environments: &[BTreeMap<String, String>],
) -> Vec<String> {
    let environments = Environments::recorded(home, agent_environments);
    let environments = environments.each();
    trust_files()
        .into_iter()
        .flat_map(|trust| trust.rebase(&environments, moves))
        .collect()
}

/// Each distinct trust file of the integrations Shoal knows.
fn trust_files() -> Vec<&'static TrustFile> {
    let integrations = IntegrationKind::ALL
        .iter()
        .map(|kind| integration(*kind))
        .chain(ADDED.iter().map(|added| added.integration));
    let mut files: Vec<&'static TrustFile> = Vec::new();
    for trust in integrations.filter_map(|integration| integration.trust_file()) {
        if !files.iter().any(|known| std::ptr::eq(*known, trust)) {
            files.push(trust);
        }
    }
    files
}

/// The directories a repository's removal stops trusting: its checkout, its
/// workspaces directory and its workspaces.
fn repository_paths(
    repository: &Repository,
    workspace_paths: &[std::path::PathBuf],
) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for path in std::iter::once(&repository.path)
        .chain(std::iter::once(&repository.workspaces_dir))
        .chain(workspace_paths.iter())
    {
        let path = trust_key(path);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// `path` as a trust entry spells it: canonical, as launches trust it, or
/// for a path that is gone, such as a removed or moved directory, its
/// parent's canonical path with its name.
fn trust_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .or_else(|error| {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(error);
            };
            std::fs::canonicalize(parent).map(|parent| parent.join(name))
        })
        .unwrap_or_else(|_| path.to_owned())
}

fn claude_config(environment: &AgentEnvironment) -> Result<std::path::PathBuf> {
    env::claude_config_dir_from(|name| environment.variable(name)).map(|dir| {
        dir.unwrap_or_else(|| environment.home.to_owned())
            .join(".claude.json")
    })
}

pub(super) fn codex_config(environment: &AgentEnvironment) -> Result<std::path::PathBuf> {
    let variable = |name: &str| environment.variable(name);
    Ok(codex_home(&variable, environment.home)?.join("config.toml"))
}

/// The directory Codex keeps its config and login in: `.codex` under `home`
/// unless `CODEX_HOME`, which `variable` reads, moves it.
pub(super) fn codex_home(
    variable: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    home: &std::path::Path,
) -> Result<std::path::PathBuf> {
    Ok(env::codex_home_from(variable)?.unwrap_or_else(|| home.join(".codex")))
}

/// The directories a launch in `directory` trusts: `repository`'s checkout
/// and shared workspaces directory, then each of `directory` and `added`,
/// the other working directories the launch gives its agent, that no path
/// before it covers; without a repository `directory` heads them. Claude
/// Code keys every worktree's trust by the checkout and asks about each
/// added directory no entry covers, looking up one outside a Git repository
/// under each parent, so the workspaces directory covers the temporary
/// directories there. A directory elsewhere, such as an explicitly placed
/// worktree or a configured agent directory, needs its own project entry.
fn launch_trust_paths(
    repository: Option<&Repository>,
    directory: &Path,
    added: &[PathBuf],
) -> Vec<PathBuf> {
    let mut paths = match repository {
        Some(repository) => vec![repository.path.clone(), repository.workspaces_dir.clone()],
        None => Vec::new(),
    };
    for path in std::iter::once(directory).chain(added.iter().map(PathBuf::as_path)) {
        if !paths.iter().any(|trusted| covers(trusted, path)) {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// The repositories among `registered` whose removal or move drops one of
/// `trusted`, the entries a launch adds: those whose workspaces directory
/// is one of them, as a chat without a repository trusts the directories of
/// the repositories it reaches outside its own directory.
pub fn repositories_trusted<'r>(
    registered: &'r [Repository],
    trusted: &[PathBuf],
) -> Vec<&'r Repository> {
    let trusted: Vec<PathBuf> = trusted.iter().map(|path| trust_key(path)).collect();
    (registered.iter())
        .filter(|repository| trusted.contains(&trust_key(&repository.workspaces_dir)))
        .collect()
}

/// Whether trusting `trusted` trusts `path`: as trust entries spell both,
/// `path` is `trusted` or lies below it.
fn covers(trusted: &Path, path: &Path) -> bool {
    trust_key(path).starts_with(trust_key(trusted))
}

/// Record the workspace as trusted in Claude Code's `.claude.json` so
/// `claude` starts without its workspace trust dialog. Returns whether the
/// file changed, creating it when needed.
fn trust_claude_workspace(config: &std::path::Path, workspace: &std::path::Path) -> Result<bool> {
    use serde_json::Value;
    let workspace = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_owned());
    let key = workspace
        .to_str()
        .context("workspace path is not UTF-8")?
        .to_owned();
    let _lock = lock_trust_config(config)?;
    let text = crate::fsutil::read_optional(config)
        .with_context(|| format!("read {}", config.display()))?
        .unwrap_or_else(|| "{}".into());
    let mut root: Value =
        serde_json::from_str(&text).with_context(|| format!("parse {}", config.display()))?;
    let project = root
        .as_object_mut()
        .context("Claude config is not a JSON object")?
        .entry("projects")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("Claude config `projects` is not a JSON object")?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("Claude project entry is not a JSON object")?;
    if project.get("hasTrustDialogAccepted") == Some(&Value::Bool(true)) {
        return Ok(false);
    }
    project.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
    let directory = config.parent().context("Claude config has no parent")?;
    std::fs::create_dir_all(directory)?;
    atomic::replace_atomically(
        config,
        &serde_json::to_vec_pretty(&root)?,
        ReplaceOptions {
            permissions: Permissions::Preserve,
            sync: false,
        },
    )
    .with_context(|| format!("replace {}", config.display()))?;
    Ok(true)
}

fn remove_claude_trust(config: &std::path::Path, paths: &[std::path::PathBuf]) -> Result<bool> {
    use serde_json::Value;

    let Some((config, _lock)) = lock_existing_trust_config(config)? else {
        return Ok(false);
    };
    let text = crate::fsutil::read_optional(&config)
        .with_context(|| format!("read {}", config.display()))?
        .unwrap_or_else(|| "{}".into());
    let mut root: Value =
        serde_json::from_str(&text).with_context(|| format!("parse {}", config.display()))?;
    let Some(projects) = root.get_mut("projects") else {
        return Ok(false);
    };
    let projects = projects
        .as_object_mut()
        .context("Claude config `projects` is not a JSON object")?;
    let mut changed = false;
    for path in paths {
        let key = path.to_str().context("trust path is not UTF-8")?;
        let remove_project = if let Some(project) = projects.get_mut(key) {
            let project = project
                .as_object_mut()
                .context("Claude project entry is not a JSON object")?;
            changed |= project.remove("hasTrustDialogAccepted").is_some();
            project.is_empty()
        } else {
            false
        };
        if remove_project {
            projects.remove(key);
        }
    }
    if changed {
        atomic::replace_atomically(
            &config,
            &serde_json::to_vec_pretty(&root)?,
            ReplaceOptions {
                permissions: Permissions::Preserve,
                sync: false,
            },
        )
        .with_context(|| format!("replace {}", config.display()))?;
    }
    Ok(changed)
}

fn trust_codex_workspace(config: &std::path::Path, workspace: &std::path::Path) -> Result<bool> {
    use toml_edit::{DocumentMut, Item, Table, value};

    let workspace = std::fs::canonicalize(workspace)?;
    let key = workspace.to_str().context("workspace path is not UTF-8")?;
    // Follow an existing config symlink instead of replacing it.
    let config = match std::fs::canonicalize(config) {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => config.to_owned(),
        Err(error) => return Err(error).with_context(|| format!("resolve {}", config.display())),
    };
    config.parent().context("Codex config has no parent")?;
    let _lock = lock_trust_config(&config)?;
    let text = crate::fsutil::read_optional(&config)
        .with_context(|| format!("read {}", config.display()))?
        .unwrap_or_default();
    let mut root: DocumentMut = text
        .parse()
        .with_context(|| format!("parse {}", config.display()))?;
    let project = root
        .entry("projects")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .context("Codex config `projects` is not a TOML table")?
        .entry(key)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .context("Codex project entry is not a TOML table")?;
    if project.get("trust_level").and_then(Item::as_str) == Some("trusted") {
        return Ok(false);
    }
    project.insert("trust_level", value("trusted"));
    atomic::replace_atomically(
        &config,
        root.to_string().as_bytes(),
        ReplaceOptions {
            permissions: Permissions::Preserve,
            sync: false,
        },
    )
    .with_context(|| format!("replace {}", config.display()))?;
    Ok(true)
}

fn remove_codex_trust(config: &std::path::Path, paths: &[std::path::PathBuf]) -> Result<bool> {
    use toml_edit::DocumentMut;

    let Some((config, _lock)) = lock_existing_trust_config(config)? else {
        return Ok(false);
    };
    let text = crate::fsutil::read_optional(&config)
        .with_context(|| format!("read {}", config.display()))?
        .unwrap_or_default();
    let mut root: DocumentMut = text
        .parse()
        .with_context(|| format!("parse {}", config.display()))?;
    let Some(projects) = root.get_mut("projects") else {
        return Ok(false);
    };
    let projects = projects
        .as_table_like_mut()
        .context("Codex config `projects` is not a TOML table")?;
    let mut changed = false;
    for path in paths {
        let key = path.to_str().context("trust path is not UTF-8")?;
        let remove_project = if let Some(project) = projects.get_mut(key) {
            let project = project
                .as_table_like_mut()
                .context("Codex project entry is not a TOML table")?;
            changed |= project.remove("trust_level").is_some();
            project.is_empty()
        } else {
            false
        };
        if remove_project {
            projects.remove(key);
        }
    }
    if changed {
        atomic::replace_atomically(
            &config,
            root.to_string().as_bytes(),
            ReplaceOptions {
                permissions: Permissions::Preserve,
                sync: false,
            },
        )
        .with_context(|| format!("replace {}", config.display()))?;
    }
    Ok(changed)
}

// This lock coordinates Shoal processes; the agents do not use it themselves.
fn lock_trust_config(config: &std::path::Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::create_dir_all(config.parent().context("agent config has no parent")?)?;
    let mut path = config.as_os_str().to_os_string();
    path.push(".shoal-lock");
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    fs2::FileExt::lock_exclusive(&lock)?;
    Ok(lock)
}

fn lock_existing_trust_config(
    config: &std::path::Path,
) -> Result<Option<(std::path::PathBuf, std::fs::File)>> {
    let config = match std::fs::canonicalize(config) {
        Ok(config) => config,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("resolve {}", config.display())),
    };
    Ok(Some((config.clone(), lock_trust_config(&config)?)))
}

#[cfg(test)]
mod tests;
