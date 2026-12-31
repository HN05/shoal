use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_refs::BranchName;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    path::Path,
};
use tokio::process::Command;

use crate::{
    caches::CacheDirectories,
    model::{ExecutionSpace, PortReservation, RepositoryPart, Space},
    paths::Paths,
    placeholders,
};
pub(crate) use inherited::inherited_port_exports;
pub use inherited::{
    agent_output, inherited_secret_exports, output_setting, own_space, own_space_without_worktree,
    own_workspace, path_without_secret_tools, without_inherited_secrets, without_secrets,
    without_shoal_variables, workspace_scope,
};
pub use launch::{Launch, hand_down, hands_down, without_own};
pub use shoal_protocol::env::*;

pub mod git;
mod inherited;
mod launch;

pub(crate) const DAEMON_HANDOFF: &str = "SHOAL_DAEMON_HANDOFF";

/// `{port.` stands for every port's.
const WORKTREE_FIELDS: [&str; 4] = ["{workspace}", "{workspace_path}", "{branch}", "{port."];

/// `{cache.` stands for every cache's.
const REPOSITORY_FIELDS: [&str; 2] = ["{repo}", "{cache."];

/// A variable naming a placeholder the space lacks stays unset, so no value
/// keeps one, such as a session every space without a worktree would share.
pub fn render_configured_environment<P: RepositoryPart>(
    values: &BTreeMap<String, String>,
    space: &Space<P>,
    repository_name: Option<&str>,
    ports: &[PortReservation],
    caches: &CacheDirectories,
    tmp_dir: Option<&Path>,
) -> BTreeMap<String, OsString> {
    let (mut fields, lacking) = space_fields(space, repository_name);
    let mut port_values = Vec::new();
    for port in ports {
        port_values.push((format!("{{port.{}}}", port.name), port.port.to_string()));
    }
    fields.extend(
        port_values
            .iter()
            .map(|(name, value)| (name.as_str(), std::ffi::OsStr::new(value))),
    );
    render_environment(&without(values, &lacking), fields, caches, tmp_dir)
}

fn space_fields<'a, P: RepositoryPart>(
    space: &'a Space<P>,
    repository_name: Option<&'a str>,
) -> (Vec<(&'a str, &'a OsStr)>, Vec<&'static str>) {
    if let Some(worktree) = space.worktree() {
        let fields = workspace_fields(
            worktree.directory_name(),
            &worktree.path,
            worktree.branch().map(BranchName::as_str),
            repository_name.unwrap_or_default(),
        );
        return (fields, Vec::new());
    }
    let path = ("{path}", space.workdir.path().as_os_str());
    match repository_name {
        Some(name) => (
            vec![path, ("{repo}", OsStr::new(name))],
            WORKTREE_FIELDS.to_vec(),
        ),
        None => (
            vec![path],
            [WORKTREE_FIELDS.as_slice(), &REPOSITORY_FIELDS].concat(),
        ),
    }
}

fn without(values: &BTreeMap<String, String>, fields: &[&str]) -> BTreeMap<String, String> {
    (values.iter())
        .filter(|(_, value)| !fields.iter().any(|field| value.contains(field)))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// `{workspace}` is `.seed`, a name no workspace's directory has, so what
/// `[env]` derives from it never clashes with a workspace's.
pub fn render_seed_environment(
    values: &BTreeMap<String, String>,
    worktree: &Path,
    branch: &str,
    repository_name: &str,
    caches: &CacheDirectories,
) -> BTreeMap<String, OsString> {
    let fields = workspace_fields(".seed", worktree, Some(branch), repository_name);
    render_environment(values, fields, caches, None)
}

/// `values` with each `{cache.NAME}` placeholder replaced by that cache's
/// directory in `caches`, as for work that names no workspace path.
pub fn render_cache_placeholders(
    values: &BTreeMap<String, String>,
    caches: &CacheDirectories,
) -> BTreeMap<String, OsString> {
    render_environment(values, Vec::new(), caches, None)
}

fn workspace_fields<'a>(
    directory: &'a str,
    path: &'a Path,
    branch: Option<&'a str>,
    repository_name: &'a str,
) -> Vec<(&'a str, &'a OsStr)> {
    vec![
        ("{workspace}", OsStr::new(directory)),
        ("{workspace_path}", path.as_os_str()),
        ("{path}", path.as_os_str()),
        ("{repo}", OsStr::new(repository_name)),
        ("{branch}", OsStr::new(branch.unwrap_or_default())),
    ]
}

/// A variable naming a cache the work cannot use, such as a copy cache
/// outside a worktree, stays unset.
fn render_environment(
    values: &BTreeMap<String, String>,
    fields: Vec<(&str, &std::ffi::OsStr)>,
    caches: &CacheDirectories,
    tmp_dir: Option<&Path>,
) -> BTreeMap<String, OsString> {
    let unavailable: Vec<_> = (caches.unavailable().iter())
        .map(|name| format!("{{cache.{name}}}"))
        .collect();
    let unavailable: Vec<&str> = unavailable.iter().map(String::as_str).collect();
    let values = without(values, &unavailable);
    let cache_keys: Vec<_> = caches
        .located()
        .iter()
        .map(|(name, directory)| (format!("{{cache.{name}}}"), directory))
        .collect();
    let mut fields = fields;
    fields.extend(
        cache_keys
            .iter()
            .map(|(key, directory)| (key.as_str(), directory.as_os_str())),
    );
    let mut rendered: BTreeMap<_, _> = tmp_dir
        .map(|directory| (TMPDIR.to_owned(), directory.as_os_str().to_owned()))
        .into_iter()
        .collect();
    rendered.extend(
        values
            .iter()
            .map(|(name, value)| (name.clone(), placeholders::render_os(value, &fields))),
    );
    rendered
}

pub fn apply_configured(command: &mut Command, values: &BTreeMap<String, OsString>) {
    for (name, value) in values {
        if name == PATH_PREFIX {
            prepend_path(command, value);
        } else {
            command.env(name, value);
        }
    }
}

pub fn prepend_path(command: &mut Command, directories: &OsStr) {
    let current = command
        .as_std()
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .and_then(|(_, value)| value.map(OsStr::to_owned))
        .unwrap_or_else(|| inherited_path().to_owned());
    if let Ok(path) = joined_path(directories, &current) {
        command.env("PATH", path);
    }
}

fn space_identity(space: &ExecutionSpace, paths: &Paths) -> BTreeMap<String, OsString> {
    let mut values = BTreeMap::from([
        (SPACE.into(), space.id.clone().into()),
        (STATE_DIR.into(), paths.state.as_os_str().to_owned()),
    ]);
    if space.worktree.is_some() {
        values.insert(WORKSPACE_NAME.into(), space.directory_name().into());
    }
    values
}

pub fn apply_space_identity(
    command: &mut Command,
    space: &ExecutionSpace,
    paths: &Paths,
    env: &Environment,
) {
    hand_down(command.as_std_mut());
    let inherited = match space.worktree {
        Some(_) => inherited_port_exports(env),
        None => not_worktree_identity(env),
    };
    for name in inherited {
        command.env_remove(name);
    }
    command
        .envs(space_identity(space, paths))
        .env_remove(SHELL_DIRECTIVE);
}

/// An execution's processes get this environment last, so no configured
/// variable replaces or removes it.
pub fn execution_environment(
    space: &ExecutionSpace,
    paths: &Paths,
    ports: &[PortReservation],
    token: &ScopeToken,
) -> BTreeMap<String, OsString> {
    let mut values = match space.worktree {
        Some(_) => workspace_environment(space, paths, ports),
        None => BTreeMap::new(),
    };
    values.insert(SCOPE_TOKEN.into(), token.expose().into());
    values
}

fn not_worktree_identity(env: &Environment) -> Vec<OsString> {
    let mut names = inherited_port_exports(env);
    names.extend(
        [
            EXECUTION_ID,
            WORKSPACE_PATH,
            WORKSPACE_NAME,
            RESERVED_PORT_ENV,
        ]
        .map(OsString::from),
    );
    names
}

pub fn chat_environment(chat: &SpaceId, paths: &Paths) -> BTreeMap<String, OsString> {
    BTreeMap::from([
        (SPACE.into(), chat.clone().into()),
        (STATE_DIR.into(), paths.state.as_os_str().to_owned()),
    ])
}

pub fn workspace_environment(
    space: &ExecutionSpace,
    paths: &Paths,
    ports: &[PortReservation],
) -> BTreeMap<String, OsString> {
    let mut values = space_identity(space, paths);
    values.insert(WORKSPACE_PATH.into(), space.path.as_os_str().to_owned());
    values.insert(
        RESERVED_PORT_ENV.into(),
        ports
            .iter()
            .map(|port| port.env_var.as_str())
            .collect::<Vec<_>>()
            .join(":")
            .into(),
    );
    values.extend(
        ports
            .iter()
            .map(|port| (port.env_var.clone(), port.port.to_string().into())),
    );
    values
}

pub fn selects_json(setting: Option<&OsStr>) -> Result<bool> {
    match setting.map(OsStr::to_str) {
        None | Some(Some("" | "text")) => Ok(false),
        Some(Some("json")) => Ok(true),
        Some(_) => bail!(
            "{OUTPUT} must be `json` or `text`, not {:?}",
            setting.unwrap_or_default()
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests;
